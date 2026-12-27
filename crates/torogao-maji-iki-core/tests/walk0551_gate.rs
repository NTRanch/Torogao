//! Gate tests for the pass-3 autowalk adaptation (`walk0551`).

use torogao_maji_iki_core::config0551::AutoPlayConfigData;
use torogao_maji_iki_core::walk0551::*;

struct MockGeom {
    present: [bool; 16],
    overlap_pairs: Vec<(usize, usize)>,
    passable_pairs: Vec<(usize, usize)>,
    diag_pairs: Vec<(usize, usize)>,
    loop_arena: bool,
    gate: bool,
}

impl MockGeom {
    fn new() -> Self {
        let mut present = [false; 16];
        present[0] = true;
        present[1] = true;
        present[2] = true;
        present[3] = true;
        MockGeom {
            present,
            overlap_pairs: vec![(0, 1), (1, 2)],
            passable_pairs: vec![(0, 1), (1, 2)],
            diag_pairs: vec![(2, 3)],
            loop_arena: true,
            gate: false,
        }
    }
}

impl CircleGeom for MockGeom {
    fn is_present(&self, i: usize) -> bool {
        self.present[i]
    }
    fn overlaps(&self, a: usize, b: usize) -> bool {
        self.overlap_pairs
            .iter()
            .any(|&(x, y)| (x == a && y == b) || (x == b && y == a))
    }
    fn passable_overlap(&self, a: usize, b: usize) -> bool {
        self.passable_pairs
            .iter()
            .any(|&(x, y)| (x == a && y == b) || (x == b && y == a))
    }
    fn is_loop_arena(&self) -> bool {
        self.loop_arena
    }
    fn is_loop_diag_pair(&self, a: usize, b: usize) -> bool {
        self.diag_pairs
            .iter()
            .any(|&(x, y)| (x == a && y == b) || (x == b && y == a))
    }
    fn gate_open(&self) -> bool {
        self.gate
    }
    fn loop_edge_of(&self, _a: usize, _b: usize) -> i32 {
        -1
    }
    fn edge_pullable(&self, _edge: usize) -> bool {
        false
    }
}

#[test]
fn dir_score_round_and_choice() {
    let mut score = DirScore::new();
    score.begin(1.0);
    assert!(!score.any_danger);
    // Block every direction pointing back toward a threat in
    // +x (uAway = +x), except the ones still facing +x.
    score.term(0, true);
    score.block((1.0, 0.0), -0.5, 1.0, false, false);
    assert!(score.any_danger);
    // Direction 0 (straight +x, away from the threat) stays open.
    assert_eq!(score.danger(0), 0.0);
    assert!(score.threat_blocked, "full block under a threat term");
    let chosen = score.choose((1.0, 0.0), false, -1);
    assert_eq!(chosen, 0);
    assert!(!score.last_all_blocked);
    // TopBlocker reports the term with the widest mask.
    let (term, count) = score.top_blocker();
    assert_eq!(term, 0);
    assert!(count >= 8);
    // Nearest picks the closest compass point.
    assert_eq!(score.nearest((0.9, 0.1)), 0);
    assert_eq!(score.nearest((0.0, -1.0)), 12);
    // ConeCos: inside the hit radius the cone is 0.
    assert_eq!(DirScore::cone_cos(10.0, 5.0), 0.0);
    assert!(DirScore::cone_cos(10.0, 100.0) > 0.0);
}

#[test]
fn dir_score_all_blocked_escape() {
    let mut score = DirScore::new();
    score.begin(2.0);
    // Circle-space dirs squash y by the map rate.
    let cs = score.dir_cs(4);
    assert!((cs.1 - 1.0).abs() < 0.001 && cs.0.abs() < 0.001);
    for k in 0..16 {
        score.add_dir(k, 2.0);
    }
    let chosen = score.choose((0.0, 0.0), true, -1);
    assert!(score.last_all_blocked);
    assert_eq!(score.last_dir, chosen);
}

#[test]
fn tactics_table_and_stage_values() {
    let t = Tactics::new();
    // Stage-specific values apply only on their stage.
    assert_eq!(t.get(tactic::PATROL, "radius_ratio", 0, false), 0.7);
    assert_eq!(t.get(tactic::PATROL, "radius_ratio", 3, false), 0.35);
    assert_eq!(t.get(tactic::WEDGE, "enabled", 0, false), 0.0);
    assert_eq!(t.get(tactic::WEDGE, "enabled", 5, false), 1.0);
    assert!(t.on(tactic::EVADE, 0, false), "evade has no enabled val");
    assert!(!t.on(tactic::HOLE_PUSH, 0, false));
    assert_eq!(Tactics::tactic_of_row("ring_escape"), tactic::RING as i32);
    assert_eq!(Tactics::tactic_of_row("nope"), -1);
    // Typed accessor clamps.
    assert_eq!(t.patrol_period(0, false), 180);
    assert_eq!(t.camp_leash(0, false), 50.0);
    assert_eq!(t.ring_shield_margin(0, false), 16.0);
    assert_eq!(t.noise_cone_side_run(0, false), 120.0);
    // Unknown keys read 0 and report unknown.
    assert_eq!(t.get_known(tactic::PATROL, "nope", 0, false), (0.0, false));
}

#[test]
fn tactics_overrides_legacy_and_text() {
    let mut t = Tactics::new();
    let data = AutoPlayConfigData {
        patrol_radius_ratio: 0.5,
        tactic_overrides: "patrol.period=240; bogus.item=1; farm.hp_floor=oops".to_string(),
        ..AutoPlayConfigData::default()
    };
    let json = "{\"patrol_radius_ratio\": 0.5, \"other\": 1}";
    let load = t.load_overrides(Some(json), Some(&data));
    // Legacy key applied because it appears at the JSON top level.
    assert_eq!(t.get(tactic::PATROL, "radius_ratio", 0, true), 0.5);
    // Text override applied; overrides do not apply without the harness.
    assert_eq!(t.get(tactic::PATROL, "period", 0, true), 240.0);
    assert_eq!(t.get(tactic::PATROL, "period", 0, false), 180.0);
    // Both bad items are reported unknown.
    assert_eq!(load.unknown_items.len(), 2);
    assert!(load.summary_event.is_some());
    // Reloading the same inputs produces no new summary event.
    let load2 = t.load_overrides(Some(json), Some(&data));
    assert_eq!(load2.summary_event, None);
    // ScanTopKeys only sees depth-1 keys.
    let keys = scan_top_keys("{\"a\": {\"b\": 1}, \"c\": [1, {\"d\": 2}], \"e\": \"x\"}");
    assert_eq!(
        keys,
        vec!["a".to_string(), "c".to_string(), "e".to_string()]
    );
    assert_eq!(try_parse_tactic_val("True"), Some(1.0));
    assert_eq!(try_parse_tactic_val("0.25"), Some(0.25));
    assert_eq!(try_parse_tactic_val("abc"), None);
}

#[test]
fn tactic_observer_debounces_30_frames() {
    let mut obs = TacticObserver::new();
    for f in 0..29 {
        assert!(obs.observe(0, true, f).is_none());
    }
    let flip = obs.observe(0, true, 29).unwrap();
    assert_eq!(
        flip,
        TacticFlip {
            tactic: 0,
            on: true,
            since_frame: 0
        }
    );
    // A single differing frame does not flip back.
    assert!(obs.observe(0, false, 30).is_none());
    assert!(
        obs.observe(0, true, 31).is_none(),
        "run resets when reading matches"
    );
}

#[test]
fn circle_searches() {
    let g = MockGeom::new();
    let reach = reachable_circles(&g, 0);
    assert!(
        reach[0] && reach[1] && reach[2] && reach[3],
        "diag pair reaches 3 in a loop arena"
    );
    assert!(!reach[4]);
    assert!(circle_reachable(&g, 0, 2));
    assert!(
        !circle_reachable(&g, 0, 3),
        "overlaps do not include diag pairs"
    );
    assert_eq!(first_diag_hop(&g, 0, 3), Some((2, 3)));
    assert_eq!(
        first_diag_hop(&g, 0, 2),
        None,
        "no diag hop on a plain path"
    );
    // Out-of-range and non-arena guards.
    assert_eq!(first_diag_hop(&g, 0, 0), None);
    let mut g2 = MockGeom::new();
    g2.loop_arena = false;
    assert_eq!(first_diag_hop(&g2, 0, 3), None);
    assert!(!reachable_circles(&g2, 0)[3]);
}

#[test]
fn pickup_memory_giveup_and_eviction() {
    let mut mem = PickupMemory::new();
    let key = pickup_key(true, false, 7);
    assert_eq!(key, 100_007);
    assert_eq!(pickup_key(false, true, 7), 200_007);
    assert_eq!(pickup_key(false, false, 7), 300_007);
    for i in 0..89 {
        assert!(mem.note_contact(key, i).is_none());
    }
    let giveup = mem.note_contact(key, 89).unwrap();
    assert_eq!(giveup, (key, 90));
    assert!(mem.is_blocked(key, 100));
    assert!(
        !mem.is_blocked(key, 89 + 1800),
        "block expires after 1800 frames"
    );
    // A different key resets the contact counter.
    let mut mem2 = PickupMemory::new();
    for i in 0..50 {
        mem2.note_contact(1, i);
    }
    assert!(mem2.note_contact(2, 50).is_none());
}

#[test]
fn progress_tracker_slow_stuck_stalled() {
    let mut tracker = ProgressTracker::new();
    let mut cure = CureMemory::default();
    let mut pickups = PickupMemory::new();
    let sample = |kind: &str| ProgressSample {
        pos: (10.0, 10.0),
        engage: true,
        kind: kind.to_string(),
        all_blocked: false,
        player_hp: 100,
        boss_hp: -1,
        break_counter: 0,
    };
    // Standing still while engaged: slow at 120 slow ticks.
    let mut change = None;
    for f in 0..130 {
        if let Some(c) = tracker.tick(&sample("seek"), &mut cure, &mut pickups, f, false, 600) {
            change = Some(c);
        }
    }
    let change = change.expect("slow transition fires");
    assert_eq!(change.value, "slow");
    assert_eq!(change.prev, "");
    // Keep standing: stuck at 360 slow ticks.
    let mut change = None;
    for f in 130..400 {
        if let Some(c) = tracker.tick(&sample("seek"), &mut cure, &mut pickups, f, false, 600) {
            change = Some(c);
        }
    }
    let change = change.expect("stuck transition fires");
    assert_eq!(change.value, "stuck");
    // Moving again clears back to ok.
    let mut moved = sample("seek");
    moved.pos = (30.0, 10.0);
    let change = tracker
        .tick(&moved, &mut cure, &mut pickups, 500, false, 600)
        .unwrap();
    assert_eq!(change.value, "");
    // Hold kinds never go slow.
    let mut tracker2 = ProgressTracker::new();
    for f in 0..200 {
        let c = tracker2.tick(
            &sample("camp_drain"),
            &mut cure,
            &mut pickups,
            f,
            false,
            600,
        );
        assert!(c.is_none());
    }
}

#[test]
fn progress_cures() {
    let mut cure = CureMemory {
        last_row: "patrol".to_string(),
        ..CureMemory::default()
    };
    let mut pickups = PickupMemory::new();
    assert_eq!(cure.progress_stage1("seek", &mut pickups, 0), "patrol_flip");
    assert_eq!(cure.patrol_sign, -1);
    cure.last_row = "camp".to_string();
    assert_eq!(cure.progress_stage1("seek", &mut pickups, 10), "camp_yield");
    assert_eq!(cure.excl_until, 310);
    // Stage 2: boss siege + row exclusion join with +.
    cure.last_row = "goal".to_string();
    let act = cure.progress_stage2(true, 600, &mut pickups, 20);
    assert_eq!(act, "siege+excl:goal");
    assert_eq!(cure.siege_left, 600);
    assert_eq!(cure.excl_until, 1820);
    // Override rows are never excluded.
    cure.last_row = "override".to_string();
    assert_eq!(cure.progress_stage2(false, 600, &mut pickups, 30), "");
}

#[test]
fn stray_intercept_and_controller_tables() {
    let mut stray = StrayIntercept::new();
    // Slow player: the orbit position itself.
    let pos = stray.intercept_pos((50.0, 0.0), (0.0, 0.0), 1, (0.0, 0.0));
    assert_eq!(pos, (50.0, 0.0));
    assert_eq!(contact_dist_for_kind("shiori"), 8.0);
    assert_eq!(contact_dist_for_kind("boss_flee"), 0.0);
    assert_eq!(contact_dist_for_kind("enemy_keep_dist"), 40.0);
    assert_eq!(contact_dist_for_kind("whatever"), 28.0);
    assert_eq!(lever_gacha_vector(0), (0.0, 1.0));
    assert_eq!(lever_gacha_vector(3), (1.0, 0.0));
    assert_eq!(lever_gacha_vector(6), (0.0, -1.0));
    assert_eq!(lever_gacha_vector(9), (-1.0, 0.0));
    assert_eq!(lever_gacha_vector(12), (0.0, 1.0));
}

struct MockSpec;

impl SpecGeom for MockSpec {
    fn handcuff(&self, idx: usize) -> Option<HandcuffView> {
        if idx < 14 {
            Some(HandcuffView {
                defined: true,
                state_empty: false,
                circle: 2,
                parent: 1,
                dir: (1.0, 0.0),
            })
        } else {
            None
        }
    }
    fn koharu_handcuff(&self) -> Option<usize> {
        Some(3)
    }
    fn circle_offset(&self, _circle: i32) -> i32 {
        1
    }
    fn circle_present(&self, _circle: i32) -> bool {
        true
    }
    fn circle_center(&self, _circle: i32) -> (f32, f32) {
        (100.0, 50.0)
    }
    fn circle_dir(&self, _circle: i32) -> (f32, f32) {
        (0.0, 1.0)
    }
    fn circle_radius(&self, _circle: i32) -> f32 {
        80.0
    }
    fn circle_neck(&self, _circle: i32) -> (f32, f32) {
        (100.0, 130.0)
    }
    fn pull_anchor_pos(&self, _idx: usize) -> (f32, f32) {
        (10.4, 20.6)
    }
    fn pull_anchor_home_b(&self, _idx: usize) -> (f32, f32) {
        (30.0, 40.0)
    }
    fn holding_pull_anchor(&self, _idx: usize) -> bool {
        false
    }
    fn apply_y(&self, y: f32) -> f32 {
        y
    }
}

#[test]
fn spec_grammar_resolution() {
    let g = MockSpec;
    assert_eq!(resolve_auto_walk_target(&g, "xy:5,-3"), Some((5, -3)));
    assert_eq!(resolve_auto_walk_target(&g, "xy:5"), None);
    // Anchor positions round half-to-even.
    assert_eq!(resolve_auto_walk_target(&g, "pull_a:2"), Some((10, 21)));
    assert_eq!(resolve_auto_walk_target(&g, "pull_a"), Some((10, 21)));
    assert_eq!(resolve_auto_walk_target(&g, "pull_b:2"), Some((30, 40)));
    assert_eq!(
        resolve_auto_walk_target(&g, "pull_a:14"),
        None,
        "handcuffs run 0..14"
    );
    assert_eq!(resolve_auto_walk_target(&g, "lock:1"), Some((10, 21)));
    assert_eq!(resolve_auto_walk_target(&g, "koharu"), Some((10, 21)));
    // Circle specs: centre / far / near / neck.
    assert_eq!(
        resolve_auto_walk_target(&g, "circle_center:1"),
        Some((100, 50))
    );
    assert_eq!(
        resolve_auto_walk_target(&g, "circle_far:1"),
        Some((100, 100))
    );
    assert_eq!(
        resolve_auto_walk_target(&g, "circle_near:1"),
        Some((100, 0))
    );
    assert_eq!(resolve_auto_walk_target(&g, "neck:1"), Some((100, 130)));
    assert_eq!(resolve_auto_walk_target(&g, "circle_center:16"), None);
    assert_eq!(resolve_auto_walk_target(&g, "bogus:1"), None);
    assert_eq!(resolve_auto_walk_target(&g, ""), None);
}
