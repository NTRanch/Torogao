//! Per-family tests. Every family carries a positive control: a
//! known-bad input that must NOT convert / unlock / swap, asserted
//! alongside the acceptance it guards.

use crate::dual_protagonist::{Dual, DualTable, Lead};
use crate::evidence_loop::{Disposition, EvidenceTable, Shop};
use crate::session_loop::{Loop, LoopTable, Phase};

// F1 — scarcity-funded session loop (BUNNY GARDEN 2)
#[test]
fn session_loop_earn_liquidate_spend_and_variant_swap() {
    let t = LoopTable::default();
    let mut l = Loop::new();
    // Earn phase: weekday 0 is not a venue day.
    assert!(!l.enter_venue(&t), "venue must refuse a non-venue day");
    assert!(l.work(&t, "shift"));
    assert_eq!(l.cash, 40);
    // Positive control: an unknown job pays nothing.
    assert!(!l.work(&t, "lottery"), "unknown job must not pay");
    assert_eq!(l.cash, 40);
    // Liquidation: each possession sells exactly once.
    assert!(l.liquidate(&t, "console"));
    assert_eq!(l.cash, 100);
    assert!(
        !l.liquidate(&t, "console"),
        "a sold possession must not sell twice"
    );
    assert!(
        !l.liquidate(&t, "yacht"),
        "an unowned possession must not sell"
    );
    assert_eq!(l.cash, 100);
    // Advance to a venue day (weekday 5).
    for _ in 0..5 {
        assert!(l.next_day());
    }
    assert!(l.enter_venue(&t));
    // Positive control: the earn phase is closed inside the venue.
    assert!(!l.work(&t, "shift"), "no earning inside the venue sink");
    // Below threshold the base variant serves.
    assert_eq!(l.variant_for(&t, "song_a"), "song_a");
    assert!(l.order(&t, "house_pour", "host_a"));
    assert!(l.order(&t, "house_pour", "host_a"));
    assert_eq!(l.cash, 60);
    assert_eq!(l.intoxication, 2);
    assert_eq!(l.affection.get("host_a"), Some(&2));
    // At threshold the alternate variant swaps in.
    assert_eq!(l.variant_for(&t, "song_a"), "song_a_tipsy");
    assert_eq!(l.variant_for(&t, "chat_a"), "chat_a_tipsy");
    // Positive control: an unknown venue item spends nothing.
    assert!(!l.order(&t, "gold_watch", "host_a"));
    assert_eq!(l.cash, 60);
    // Time-box: the session expires at budget and state resets.
    assert!(l.advance_minutes(&t, 120));
    assert_eq!(l.phase, Phase::Earn);
    assert_eq!(l.intoxication, 0);
    assert_eq!(l.variant_for(&t, "song_a"), "song_a");
}

#[test]
fn session_loop_unaffordable_order_converts_nothing() {
    let t = LoopTable::default();
    let mut l = Loop::new();
    for _ in 0..5 {
        assert!(l.next_day());
    }
    assert!(l.enter_venue(&t));
    // Cash is 0: the only sink refuses, and nothing is gained.
    assert!(
        !l.order(&t, "soda", "host_a"),
        "unaffordable order must not convert"
    );
    assert_eq!(l.cash, 0);
    assert_eq!(l.intoxication, 0);
    assert!(l.affection.get("host_a").is_none());
}

// F2 — job-minigame-yields-evidence loop (Sex, Secrets & Used Tech)
#[test]
fn evidence_loop_job_yields_spendable_evidence_once() {
    let t = EvidenceTable::default();
    let mut s = Shop::new(10);
    assert!(s.complete_job(&t, "data_recovery"));
    assert_eq!(s.cash, 45);
    assert_eq!(s.stamina, 7);
    assert_eq!(s.held, vec!["ledger_photos".to_string()]);
    // Trade: cash in, small relationship cost.
    assert!(s.spend_evidence(&t, "ledger_photos", Disposition::Trade));
    assert_eq!(s.cash, 125);
    assert_eq!(s.relationships.get("client_a"), Some(&-1));
    // Positive control: spent evidence cannot be spent again.
    assert!(
        !s.spend_evidence(&t, "ledger_photos", Disposition::Expose),
        "already-spent evidence must not convert again"
    );
    assert_eq!(s.cash, 125);
    assert_eq!(s.reputation, 0);
    assert_eq!(s.relationships.get("client_a"), Some(&-1));
}

#[test]
fn evidence_loop_keep_and_expose_consequences() {
    let t = EvidenceTable::default();
    let mut keep = Shop::new(10);
    assert!(keep.complete_job(&t, "data_recovery"));
    assert!(keep.spend_evidence(&t, "ledger_photos", Disposition::Keep));
    assert_eq!(keep.relationships.get("client_a"), Some(&2));
    assert_eq!(keep.cash, 45, "keeping pays no trade price");

    let mut expose = Shop::new(10);
    assert!(expose.complete_job(&t, "data_recovery"));
    assert!(expose.spend_evidence(&t, "ledger_photos", Disposition::Expose));
    assert_eq!(expose.reputation, 3);
    assert_eq!(expose.relationships.get("client_a"), Some(&-5));

    // Positive control: evidence never recovered cannot be spent.
    let mut empty = Shop::new(10);
    assert!(!empty.spend_evidence(&t, "ledger_photos", Disposition::Trade));
    assert_eq!(empty.cash, 0);
    // Positive control: a job beyond stamina pays and yields nothing.
    let mut tired = Shop::new(2);
    assert!(
        !tired.complete_job(&t, "data_recovery"),
        "short stamina must not convert"
    );
    assert_eq!(tired.cash, 0);
    assert!(tired.held.is_empty());
}

// F3 — alternating dual-protagonist day/night structure (Double Trouble)
#[test]
fn dual_protagonist_swap_boundary_and_joint_action() {
    let t = DualTable::default();
    let mut d = Dual::new();
    assert_eq!(d.active_lead(), Lead::Day);
    assert!(d.act(&t, "interview", "witness_name"));
    // Positive control: the night lead's ability never serves by day.
    assert!(
        !d.act(&t, "lockpick", "drawer_contents"),
        "inactive lead must not act"
    );
    assert!(!d.clues.iter().any(|c| c == "drawer_contents"));
    // Positive control: a joint action mid-phase converts to nothing.
    assert!(
        !d.joint_action(&t, "twilight_interrogation"),
        "joint action outside the swap window must not convert"
    );
    assert!(!d.clues.iter().any(|c| c == "confession"));
    // Swap to night: the window opens and the joint action pays out.
    assert!(d.swap(&t));
    assert_eq!(d.active_lead(), Lead::Night);
    assert!(d.joint_action(&t, "twilight_interrogation"));
    assert!(d.clues.iter().any(|c| c == "confession"));
    // The window is spent: a second joint action in the same window fails.
    assert!(!d.joint_action(&t, "twilight_interrogation"));
    // Night abilities serve now; day abilities do not. Clues persist
    // across the boundary — planning is forced through the swap.
    assert!(d.act(&t, "lockpick", "drawer_contents"));
    assert!(!d.act(&t, "interview", "second_witness"));
    assert!(d.clues.iter().any(|c| c == "witness_name"));
    // Night -> next day.
    assert!(d.swap(&t));
    assert_eq!(d.day, 2);
    assert_eq!(d.active_lead(), Lead::Day);
}

#[test]
fn dual_protagonist_deadline_fails_closed() {
    let t = DualTable::default();
    let mut d = Dual::new();
    // Drive past the 30-day deadline by swapping night -> day 31.
    for _ in 0..30 {
        assert!(d.swap(&t));
        assert!(d.swap(&t));
    }
    assert_eq!(d.day, 31);
    assert!(d.expired(&t));
    // Positive control: after the deadline nothing acts or swaps.
    assert!(
        !d.act(&t, "interview", "late_clue"),
        "expired structure must not act"
    );
    assert!(!d.swap(&t), "expired structure must not swap");
}

// Determinism twin-run: the same scripted sequence across all
// three families, run twice from scratch, ends in identical state.
#[test]
fn twin_run_determinism() {
    // Straight-line twin run (kept explicit for auditability):
    let lt = LoopTable::default();
    let et = EvidenceTable::default();
    let dt = DualTable::default();
    let script = |l: &mut Loop, s: &mut Shop, d: &mut Dual| {
        assert!(l.work(&lt, "gig"));
        assert!(l.liquidate(&lt, "chair"));
        for _ in 0..6 {
            assert!(l.next_day());
        }
        assert!(l.enter_venue(&lt));
        assert!(l.order(&lt, "house_pour", "host_a"));
        assert!(s.complete_job(&et, "data_recovery"));
        assert!(s.spend_evidence(&et, "ledger_photos", Disposition::Keep));
        assert!(d.act(&dt, "tail", "route"));
        assert!(d.swap(&dt));
        assert!(d.joint_action(&dt, "twilight_interrogation"));
    };
    let (mut l1, mut s1, mut d1) = (Loop::new(), Shop::new(10), Dual::new());
    script(&mut l1, &mut s1, &mut d1);
    let (mut l2, mut s2, mut d2) = (Loop::new(), Shop::new(10), Dual::new());
    script(&mut l2, &mut s2, &mut d2);
    assert_eq!(l1, l2);
    assert_eq!(s1, s2);
    assert_eq!(d1, d2);
    // Hand-computed anchors: 25 (gig) + 15 (chair) - 20 (pour) = 20.
    assert_eq!(l1.cash, 20);
    assert_eq!(s1.cash, 45);
    assert_eq!(d1.clues.len(), 2);
}
