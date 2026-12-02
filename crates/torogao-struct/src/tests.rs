//! Per-family gates for torogao-struct (P3-7). Every family
//! carries a positive control: a case the mechanism must ACCEPT
//! beside the refusal it must also produce — a gate that only
//! refuses (or only accepts) is not evidence it works.
use super::abstinence::*;
use super::character_pack::*;
use super::dossier::*;
use super::dual_mode::*;
use super::epistolary::*;
use super::hub::*;
use super::investigation::*;
use super::management::{
    career_project::*, dept_base::*, lifestyle::*, skill_trade::*, sports_match::*,
};
use super::sequel::*;
use super::time_loop::*;
use super::time_pressure::obligations::{Ledger as ObligationLedger, Obligation};
use super::time_pressure::{
    deadline_prep::*, debt::*, directive::*, month_box::*, rotating_nights::*, two_phase::*,
};
use super::visitor_ledger::*;
use std::collections::{BTreeMap, BTreeSet};

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

// S1 — one graph, two traversal rules; state survives the switch.
#[test]
fn s1_dual_mode_positive_control() {
    let mut g = Graph::default();
    g.nodes = vec!["a".into(), "b".into(), "c".into()];
    g.next.insert("a".into(), "b".into());
    g.next.insert("b".into(), "c".into());
    g.requires.insert("c".into(), vec!["a".into()]);
    let mut t = Traversal::default();
    assert!(t.enter(&g, "a"));
    assert!(
        !t.enter(&g, "c"),
        "linear mode must refuse skipping the chain"
    );
    assert!(t.enter(&g, "b"));
    t.switch_mode(Mode::FreeRoam);
    assert!(
        t.enter(&g, "c"),
        "free-roam accepts once prerequisites are visited"
    );
    assert_eq!(t.visited_set(), set(&["a", "b", "c"]));
}

// S2 — declaration seeds state with no save coupling; recap is fail-closed.
#[test]
fn s2_sequel_positive_control() {
    let mut routes = BTreeMap::new();
    routes.insert(
        "route_red".to_string(),
        BTreeMap::from([("trust".to_string(), 5i64)]),
    );
    let table = SeedTable { routes };
    let d = Declaration {
        route: "route_red".into(),
        choices: BTreeMap::from([("spared".to_string(), "yes".to_string())]),
    };
    let seeded = seed_from_declaration(&table, &d).expect("declared route must seed");
    assert_eq!(seeded["trust"], 5);
    assert!(
        seed_from_declaration(
            &table,
            &Declaration {
                route: "nope".into(),
                choices: BTreeMap::new()
            }
        )
        .is_none()
    );
    let mut recap = Recap {
        required: vec!["met_heroine".into(), "chose_faction".into()],
        rebuilt: BTreeMap::new(),
    };
    assert!(recap.answer("met_heroine", 1));
    assert!(!recap.complete());
    assert!(recap.answer("chose_faction", 2));
    assert!(recap.into_state().is_some());
}

// S3 — consequences fire later, at their branch, exactly once.
#[test]
fn s3_visitor_ledger_positive_control() {
    let mut l = Ledger::default();
    l.record(
        "witch",
        "gave_potion",
        "village_return",
        "villager_transformed",
    );
    assert_eq!(l.pending(), 1);
    assert!(
        l.enter_branch("elsewhere").is_empty(),
        "must not fire early"
    );
    assert_eq!(
        l.enter_branch("village_return"),
        vec!["villager_transformed".to_string()]
    );
    assert!(
        l.enter_branch("village_return").is_empty(),
        "must not fire twice"
    );
}

// S4 — abstinence is a validated, distinct ending state.
#[test]
fn s4_abstinence_positive_control() {
    let mut g = RouteGraph {
        nodes: vec!["s1".into()],
        intimacy_nodes: set(&["s_intimate"]),
        abstinence_ending: Some("ending_abstinent".into()),
        endings: vec!["ending_abstinent".into(), "ending_romance".into()],
    };
    assert!(validate(&g).is_ok());
    assert_eq!(
        resolve(&g, &["s1".to_string()]),
        Some("ending_abstinent".to_string())
    );
    assert_eq!(resolve(&g, &["s_intimate".to_string()]), None);
    g.abstinence_ending = None;
    assert_eq!(
        validate(&g),
        Err("missing_abstinence_ending"),
        "positive control: nameless graph must be rejected"
    );
}

// S5 — deduction, admission loop, case board, fail-forward identity check.
#[test]
fn s5_investigation_positive_control() {
    let mut lock = DeductionLock {
        beat: "confession".into(),
        required_clues: set(&["letter", "key"]),
        unlocked: false,
    };
    assert!(
        !lock.solve(&set(&["letter"])),
        "partial clue set must not unlock"
    );
    assert!(lock.solve(&set(&["letter", "key"])));
    let mut gate = AdmissionGate::default();
    assert!(
        !gate.gather("hair_sample"),
        "gathering before inspection is illegal"
    );
    gate.inspect();
    assert!(gate.gather("hair_sample"));
    assert!(gate.decide(Admission::Refuse));
    let mut board = CaseBoard::default();
    board.add_clue("lipstick", EvidenceSource::IntimacyScene);
    assert!(board.pin("lipstick", "suspect_a"));
    assert!(!board.pin("unknown_clue", "suspect_a"));
    let checklist = IdentityChecklist {
        items: vec!["scar".into(), "tattoo".into(), "accent".into()],
        pass_threshold: 2,
        fail_forward_scene: "scene_suspicion".into(),
        pass_scene: "scene_unmasked".into(),
    };
    assert_eq!(
        check_identity(&checklist, &set(&["scar", "tattoo"])),
        "scene_unmasked"
    );
    assert_eq!(
        check_identity(&checklist, &set(&["scar"])),
        "scene_suspicion",
        "failure forwards to a scene, never dead-ends"
    );
}

// S6 — hub exploration gates the cinematic scene.
#[test]
fn s6_hub_positive_control() {
    let mut h = Hub {
        zones: vec!["plaza".into(), "lab".into()],
        links: vec![("plaza".into(), "lab".into())],
        collectibles: vec![("lab".into(), "sample".into())],
        puzzle_in_zone: vec![("lab".into(), "lockbox".into())],
        scene_gate: vec![("lockbox".into(), 1, "scene_revelation".into())],
        ..Default::default()
    };
    assert!(h.move_to("plaza"));
    assert!(h.unlocked_scenes().is_empty());
    assert!(h.move_to("lab"));
    assert_eq!(h.collect_here(), vec!["sample".to_string()]);
    assert!(h.solve_here("lockbox"));
    assert_eq!(h.unlocked_scenes(), vec!["scene_revelation".to_string()]);
}

// S7 — hints keyed to loop knowledge carried as save state.
#[test]
fn s7_time_loop_positive_control() {
    let table = HintTable {
        tiers: vec![(
            "vault".into(),
            "saw_code_in_loop_1".into(),
            "The code is on the cafe receipt.".into(),
        )],
    };
    let mut s = LoopState::default();
    assert_eq!(hint_for(&table, &s, "vault"), None, "no knowledge, no hint");
    s.learn("saw_code_in_loop_1");
    s.transient_flags.insert("door_open".into());
    s.reset_loop();
    assert_eq!(s.loop_count, 1);
    assert!(
        s.transient_flags.is_empty(),
        "transient state dies with the loop"
    );
    assert_eq!(
        hint_for(&table, &s, "vault").as_deref(),
        Some("The code is on the cafe receipt."),
        "knowledge survives as save state"
    );
}

// S8 — unified dossier record.
#[test]
fn s8_dossier_positive_control() {
    let mut d = Dossier {
        records: vec![CharacterRecord {
            id: "eden".into(),
            biography: "Operative.".into(),
            combat_stats: vec![("hp".into(), 40)],
            scene_unlock_index: vec![],
        }],
    };
    assert!(
        !Dossier::complete(&d.records[0]),
        "empty scene index is incomplete"
    );
    assert!(d.unlock_scene("eden", "scene_first_mission"));
    assert!(Dossier::complete(&d.records[0]));
    assert!(!d.unlock_scene("ghost", "scene_x"));
}

// S9 — pack import is fail-closed on attestation + labels.
#[test]
fn s9_character_pack_positive_control() {
    let good = PackManifest {
        id: "pack_kemo_a".into(),
        character: "kemo_a".into(),
        stages: vec!["stage_1".into()],
        art_refs: vec![],
        rules: vec![],
        age_attested: true,
        content_labels: vec!["nsfw".into()],
    };
    let mut reg = PackRegistry::default();
    assert!(reg.import(good).is_ok());
    let mut bad = PackManifest {
        id: "pack_x".into(),
        character: "x".into(),
        stages: vec!["s".into()],
        ..Default::default()
    };
    assert_eq!(reg.import(bad.clone()), Err("missing_age_attestation"));
    bad.age_attested = true;
    assert_eq!(reg.import(bad), Err("missing_content_labels"));
}

// S10 — letters build affection; affection is a passive bonus.
#[test]
fn s10_epistolary_positive_control() {
    let mut ch = Channel::default();
    ch.send("heroine", "player", 15);
    ch.send("heroine", "player", 10);
    assert_eq!(ch.passive_bonus(), 0, "unread letters grant nothing");
    assert_eq!(ch.read_all("player"), 25);
    assert_eq!(ch.passive_bonus(), 2);
    assert_eq!(ch.read_all("player"), 0, "re-reading grants nothing twice");
}

// S11a — obligations recur; zero-balance cannot pay.
#[test]
fn s11a_obligations_positive_control() {
    let mut l = ObligationLedger {
        items: vec![Obligation {
            id: "rent".into(),
            due_day: 7,
            amount: 100,
            period_days: 7,
            paid: false,
        }],
        balance: 0,
    };
    assert!(!l.pay("rent"), "zero balance fails closed");
    l.balance = 150;
    assert!(l.pay("rent"));
    assert_eq!(l.balance, 50);
    assert_eq!(l.items[0].due_day, 14, "paid obligation recurs");
    assert_eq!(l.overdue(15), vec!["rent".to_string()]);
}

// S11b — debt settles only on its weekday, in both currencies.
#[test]
fn s11b_debt_positive_control() {
    let d = Debt {
        due_weekday: 4,
        cash_due: 50,
        token_due: 3,
    };
    let (mut cash, mut tokens) = (100i64, 5i64);
    assert!(
        !settle(&d, 3, &mut cash, &mut tokens),
        "wrong weekday refuses"
    );
    assert!(settle(&d, 4, &mut cash, &mut tokens));
    assert_eq!((cash, tokens), (50, 2));
}

// S11c — prep budget is hard; finale reads accumulated prep.
#[test]
fn s11c_deadline_prep_positive_control() {
    let mut p = Prep {
        days_left: 5,
        spent: BTreeMap::new(),
    };
    assert!(!p.spend("getaway", 6), "over-budget spend refuses");
    assert!(p.spend("getaway", 3));
    assert!(p.spend("crew", 2));
    let w = BTreeMap::from([("getaway".to_string(), 10i64), ("crew".to_string(), 4)]);
    assert_eq!(p.finale_score(&w), 38);
}

// S11d — monthly directive: AP budget binds the whole plan.
#[test]
fn s11d_directive_positive_control() {
    let plan = vec![
        (Category::Management, 2, "order".to_string(), 3),
        (Category::Relationships, 1, "morale".to_string(), 5),
    ];
    let stats = run_month(3, &plan).expect("in-budget plan runs");
    assert_eq!(stats["order"], 6);
    assert_eq!(stats["morale"], 5);
    assert!(
        run_month(2, &plan).is_none(),
        "over-budget plan refuses whole"
    );
}

// S11e/f/g — two-phase loop, one-month box, expiring event currency.
#[test]
fn s11efg_phase_box_rotation_positive_control() {
    let mut lp = Loop {
        phase: Phase::Day,
        prep: 0,
        payoff_total: 0,
    };
    assert!(lp.prep(4));
    assert_eq!(lp.nightfall(3), 12);
    assert!(!lp.prep(1), "no prep at night");
    lp.dawn();
    assert!(lp.prep(1));
    assert!(tier_unlocked(29, 2, 10));
    assert!(!tier_unlocked(30, 2, 10), "the month is exactly one month");
    assert!(month_over(30));
    let mut r = Rotation {
        week: 1,
        event_currency: 0,
        lifetime_earned: 0,
    };
    r.earn(40);
    assert_eq!(r.rotate(), 40, "unspent event currency expires at rotation");
    assert_eq!(r.event_currency, 0);
    assert_eq!(r.lifetime_earned, 40);
}

// S12a — stacking departments are legitimate and power scales.
#[test]
fn s12a_dept_base_positive_control() {
    let mut b = Base::default();
    b.build("lab");
    b.build("lab");
    b.build("rest");
    assert_eq!(b.ability_power("lab", 3), 6, "duplicates stack");
    b.weekly_tick(5, 4);
    assert_eq!(b.stress, 6 + 5 - 4);
}

// S12b — skill prerequisites gate; internal market moves on own trades.
#[test]
fn s12b_skill_trade_positive_control() {
    let mut t = SkillTree::default();
    t.nodes.insert("slash".into(), vec![]);
    t.nodes.insert("whirlwind".into(), vec!["slash".into()]);
    assert!(!t.learn("whirlwind"), "prerequisite gates the tree");
    assert!(t.learn("slash"));
    assert!(t.learn("whirlwind"));
    let mut m = Market {
        base_price: 10,
        net_bought: 0,
    };
    assert_eq!(m.buy(2), 20);
    assert_eq!(m.price(), 12);
    assert_eq!(m.sell(1), 12);
}

// S12c/d — measurable career milestones; lifestyle co-derivation.
#[test]
fn s12cd_career_lifestyle_positive_control() {
    let mut p = Project {
        id: "cafe".into(),
        progress: 0,
        milestones: vec![10, 25],
        reached: 0,
    };
    assert_eq!(p.feed(12), vec![10]);
    assert!(!p.complete());
    assert_eq!(p.feed(20), vec![25]);
    assert!(p.complete());
    let d = derive(&Lifestyle {
        sleep: 5,
        exercise: 3,
        social: 2,
        study: 4,
    });
    assert_eq!(d.appearance, 5 + 6 - 2);
    assert!(d.personality.iter().any(|(k, v)| k == "energy" && *v == 8));
}

// S12e — SFW sports core: training growth unlocks the story scene.
#[test]
fn s12e_sports_match_positive_control() {
    let mut a = Athlete::default();
    let b = Athlete {
        power: 2,
        technique: 2,
        stamina: 2,
    };
    assert_eq!(story_scene_unlocked(&a, &b, "scene_win"), None);
    a.train("power", 10);
    a.train("technique", 10);
    assert_eq!(play_match(&a, &b), (3, 0));
    assert_eq!(
        story_scene_unlocked(&a, &b, "scene_win").as_deref(),
        Some("scene_win")
    );
}

// Determinism twin-run: the same scripted scenario, run twice
// from scratch, must produce identical observable state.
#[test]
fn twin_run_determinism() {
    fn scenario() -> (Vec<String>, i64, i64) {
        let mut ledger = Ledger::default();
        ledger.record("witch", "gave_potion", "return", "transformed");
        let fired = ledger.enter_branch("return");
        let mut ch = Channel::default();
        ch.send("a", "player", 25);
        ch.read_all("player");
        let d = derive(&Lifestyle {
            sleep: 4,
            exercise: 2,
            social: 3,
            study: 1,
        });
        (fired, ch.passive_bonus(), d.appearance)
    }
    assert_eq!(scenario(), scenario());
}
