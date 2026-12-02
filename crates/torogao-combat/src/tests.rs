//! Per-family tests. Each family carries a POSITIVE CONTROL: an
//! assertion on a known-bad / boundary input that must be rejected
//! or must NOT convert — a gate that cannot fail is not a gate.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn f1_kill_currency_route_and_valve() {
    let t = kill_currency::KillCurrencyTable::default();
    let mut l = kill_currency::Ledger::default();
    for _ in 0..5 { assert!(l.record_kill(&t, "wolf")); }
    assert!(l.unlock(&t, "wolf"));
    // Positive control: unknown enemy type credits nothing.
    assert!(!l.record_kill(&t, "dragon"));
    // Control: valve shut before threshold.
    assert!(!l.unlock_all(&t));
    l.loops = 12;
    assert!(l.unlock_all(&t));
    assert!(l.unlocked.iter().any(|u| u == "mage"));
}

#[test]
fn f2_incitement_converts_and_pays() {
    let mut e = incitement::Enemy { hp: 100, gauge: 0, threshold: 30 };
    assert_eq!(incitement::attack(&mut e, 5, 10).0, incitement::Outcome::Fighting);
    let (out, sig) = incitement::attack(&mut e, 5, 25);
    assert_eq!(out, incitement::Outcome::Converted);
    assert_eq!(incitement::payout(sig == 1), 1);
    // Control: no conversion, no payout.
    assert_eq!(incitement::payout(false), 0);
}

#[test]
fn f3_purification_or_revival() {
    let mut f = purification::Foe { state: purification::State::Alive, revive_delay: 10, payout: 7 };
    purification::defeat(&mut f, 0);
    let mut prog = 0;
    assert_eq!(purification::purify(&mut f, &mut prog), 7);
    assert_eq!(prog, 1);
    // Control: a foe left pending revives.
    let mut g = purification::Foe { state: purification::State::Alive, revive_delay: 5, payout: 3 };
    purification::defeat(&mut g, 0);
    purification::tick(&mut g, 5);
    assert_eq!(g.state, purification::State::Revived);
    assert_eq!(purification::purify(&mut g, &mut prog), 0);
}

#[test]
fn f4_dual_resolution_shared_framework() {
    let mut e = dual_resolution::Encounter::new(20, 15);
    assert_eq!(e.act(dual_resolution::Route::Seduce, 15), dual_resolution::Status::WonBySeduce);
    let mut f = dual_resolution::Encounter::new(20, 15);
    assert_eq!(f.act(dual_resolution::Route::Fight, 20), dual_resolution::Status::WonByFight);
    // Control: insufficient appeal stays open.
    let mut g = dual_resolution::Encounter::new(20, 15);
    assert_eq!(g.act(dual_resolution::Route::Seduce, 3), dual_resolution::Status::Open);
}

#[test]
fn f5_stat_formula_table_retunable() {
    let t = stat_formulas::default_table();
    let mut stats = BTreeMap::new();
    stats.insert("strength".to_string(), 10);
    stats.insert("arousal".to_string(), 40);
    assert_eq!(t.eval("strike", &stats), Some(10 + 15 + 10));
    // Control: unknown formula fails closed.
    assert_eq!(t.eval("nope", &stats), None);
}

#[test]
fn f6_parry_window_converts() {
    let w = timed_parry::ParryWindow { opens_at: 10, closes_at: 14, combo_gain: 3 };
    let mut combo = 0;
    assert!(timed_parry::parry(&w, 12, &mut combo));
    assert_eq!(combo, 3);
    // Control: outside the window converts nothing.
    assert!(!timed_parry::parry(&w, 20, &mut combo));
    assert_eq!(combo, 3);
}

#[test]
fn f7_mid_combo_transform_keeps_chain() {
    let mut c = weapon_form::Combo::new("blade");
    c.hit(0, 100);
    c.hit(1, 100);
    assert!(c.transform("lance", 2));
    assert_eq!(c.chain, 2);
    assert_eq!(c.form, "lance");
    // Control: at neutral the swap does not fabricate a chain.
    let mut n = weapon_form::Combo::new("blade");
    assert!(!n.transform("lance", 0));
    assert_eq!(n.chain, 0);
}

#[test]
fn f8_versus_puzzle_damage() {
    let atk = versus_puzzle::Fighter { name: "A".into(), hp: 50, kit: vec![] };
    let mut def = versus_puzzle::Fighter { name: "B".into(), hp: 50, kit: vec!["campaign".into()] };
    assert_eq!(versus_puzzle::resolve_move(&atk, &mut def, &[3, 4, 2], 10), 30);
    assert_eq!(def.hp, 20);
    // Control: a 2-match deals nothing.
    assert_eq!(versus_puzzle::resolve_move(&atk, &mut def, &[2], 10), 0);
}

#[test]
fn f9_superweapon_charge_and_fire() {
    let mut m = superweapon_defense::Mission { charge: 0, charge_max: 100, generators: 2, per_generator: 10, per_kill: 5 };
    for _ in 0..4 { m.tick(); }
    m.record_kill();
    assert!(!m.ready());
    // Control: firing early is refused and keeps charge.
    assert!(!m.fire());
    assert_eq!(m.charge, 85);
    m.tick();
    assert!(m.ready());
    assert!(m.fire());
    assert_eq!(m.charge, 0);
}

#[test]
fn f10_merge_board_overflow_and_unlock() {
    let mut b = merge_minigame::Board::new(3, vec![10, 20, 40]);
    assert!(b.drop_piece(0));
    assert!(b.drop_piece(0)); // merges to tier 1
    assert_eq!(b.score, 20);
    assert_eq!(b.unlocked(&[20, 999]), vec![true, false]);
    // Control: overflow is a fail state and further drops refuse.
    let mut c = merge_minigame::Board::new(1, vec![10, 20, 40]);
    c.drop_piece(0);
    c.drop_piece(1);
    assert!(c.overflowed);
    assert!(!c.drop_piece(0));
}

#[test]
fn f11_boss_loadout_kit_gates_traversal() {
    let mut tags = BTreeSet::new(); tags.insert("dash".to_string());
    let a = boss_loadout::Ability { id: "a1".into(), source_boss: "Boss1".into(), tags };
    let mut lo = boss_loadout::Loadout { slots: 1, equipped: vec![] };
    assert!(lo.equip(a));
    let mut need = BTreeSet::new(); need.insert("dash".to_string());
    assert!(lo.passes_gate(&need));
    // Control: slot bound and missing tag both fail closed.
    let b = boss_loadout::Ability { id: "a2".into(), source_boss: "Boss2".into(), tags: BTreeSet::new() };
    assert!(!lo.equip(b));
    let mut need2 = BTreeSet::new(); need2.insert("fly".to_string());
    assert!(!lo.passes_gate(&need2));
}

#[test]
fn f12_shared_growth_baseline_inherited() {
    let mut r = shared_growth::Roster::default();
    r.invest("lead_a", 5);
    r.invest("lead_b", 3);
    assert_eq!(r.baseline(), 3);
    assert_eq!(r.effective_level("rookie"), 3);
    // Control: baseline is the MINIMUM lead, not the max.
    assert_ne!(r.baseline(), 5);
}

#[test]
fn f13_defeat_to_recruit_kit_intact() {
    let dead = defeat_recruit::Unit { id: "pirate".into(), kit: vec!["cutlass".into()], hp: 0 };
    let mut party = vec![];
    assert!(defeat_recruit::recruit(&dead, true, &mut party));
    assert_eq!(party[0].kit, vec!["cutlass".to_string()]);
    // Control: unselected or living enemies do not join.
    assert!(!defeat_recruit::recruit(&dead, false, &mut party));
    let alive = defeat_recruit::Unit { hp: 5, ..dead.clone() };
    assert!(!defeat_recruit::recruit(&alive, true, &mut party));
}

#[test]
fn f14_dual_role_family() {
    let mut m = dual_role::Member { id: "c1".into(), combat_power: 10, production_rate: 4, relationship: 7, upgrades: 0, tale_done: false };
    assert_eq!(dual_role::role_value(&m, dual_role::Role::Partner), 7);
    // Control: upgrade gated by route progress.
    assert!(!dual_role::try_upgrade(&mut m, 1, 5));
    assert!(dual_role::try_upgrade(&mut m, 5, 5));
    assert_eq!(dual_role::role_value(&m, dual_role::Role::Combat), 12);
    // Control: tale incomplete -> no defense-roster recruitment.
    let mut roster = vec![];
    assert!(!dual_role::recruit_by_tale(&m, &mut roster));
    m.tale_done = true;
    assert!(dual_role::recruit_by_tale(&m, &mut roster));
}

#[test]
fn f15_spectator_donations_tiered() {
    let mut meta = 0;
    assert_eq!(spectator_donations::settle(&mut meta, 80, 5), 35);
    assert_eq!(meta, 35);
    // Control: low performance earns the base tier only.
    assert_eq!(spectator_donations::donations(10, 0), 10);
}

#[test]
fn f16_transformation_ladder_readout() {
    let th = [10, 50, 100];
    let names = ["base", "feral", "apex", "mythic"];
    assert_eq!(transformation_ladder::form_name(60, &th, &names), "apex");
    // Control: below the first threshold is the base form.
    assert_eq!(transformation_ladder::form_tier(0, &th), 0);
}

#[test]
fn f17_self_upgrading_board() {
    let mut b = self_upgrading_board::Board::default();
    assert_eq!(b.raid(10, &[("gem", 2)]), 2);
    assert!(b.upgrade_symbol("gem", 6, 3));
    assert_eq!(b.raid(0, &[("gem", 2)]), 8);
    // Control: unaffordable upgrade refuses and keeps materials.
    assert!(!b.upgrade_symbol("gem", 999, 1));
    assert_eq!(b.materials, 4);
}

#[test]
fn f18_one_verb_build_and_archetype_gate() {
    let b = one_verb_builds::Build { verb: "strike".into(), split: 1, chain: 1, burn: 2, archetype: "pyro".into() };
    assert_eq!(one_verb_builds::verb_damage(&b, 10), 10 * 2 + 10 + 2);
    assert!(one_verb_builds::reward_offered(&b, "pyro"));
    // Control: mismatched archetype is gated out.
    assert!(!one_verb_builds::reward_offered(&b, "frost"));
}

#[test]
fn f19_ngplus_carryover_and_expedition() {
    let mut c = ngplus_deckbuilding::Collection { cards: (0..10).map(|i| format!("c{i}")).collect(), gallery_points: 0, relationship_points: 0 };
    let (kept, archived) = ngplus_deckbuilding::carryover(&c, 500);
    assert_eq!(kept.len(), 5);
    assert_eq!(archived, 5);
    let deck = vec!["a".to_string(), "b:rare".to_string()];
    assert_eq!(ngplus_deckbuilding::expedition(&deck, &mut c), 6);
    assert_eq!(c.relationship_points, 6);
    // Control: full carryover archives nothing.
    assert_eq!(ngplus_deckbuilding::carryover(&c, 1000).1, 0);
}

/// Determinism twin-run: the same scripted encounter sequence run
/// twice must produce identical end states, value for value.
#[test]
fn determinism_twin_run() {
    fn run() -> (i64, u64, u64) {
        let mut e = dual_resolution::Encounter::new(30, 20);
        e.act(dual_resolution::Route::Fight, 7);
        e.act(dual_resolution::Route::Seduce, 9);
        let t = stat_formulas::default_table();
        let mut stats = BTreeMap::new();
        stats.insert("strength".to_string(), 12);
        stats.insert("arousal".to_string(), 20);
        let dmg = t.eval("strike", &stats).unwrap();
        let mut meta = 0;
        spectator_donations::settle(&mut meta, 75, 3);
        (dmg, meta, e.appeal as u64)
    }
    assert_eq!(run(), run());
    assert_eq!(run(), (33, 33, 9));
}
