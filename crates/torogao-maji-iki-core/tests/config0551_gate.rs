//! Gate tests for the pass-3 `AutoPlayConfig` adaptation
//! (`config0551`). Each test names the behaviour it pins.

use torogao_maji_iki_core::config0551::*;

fn core(active: bool) -> AutoPlayConfigCore {
    AutoPlayConfigCore::new(AutoPlayConfigData::default(), active, active)
}

#[test]
fn data_defaults_match_csharp_initializers() {
    let d = AutoPlayConfigData::default();
    assert_eq!(d.speed_game_multiplier, 1.0);
    assert_eq!(d.speed_adv_auto_advance_wait, 30);
    assert_eq!(d.loop5_released_ep, 17);
    assert_eq!(d.dbg_loop5_friend_mask, -1);
    assert_eq!(d.dbg_loop5_force_end, "");
    assert!(!d.skip_zako);
    assert!(d.dbg_summon_skill_overrides.is_empty());
}

#[test]
fn gated_accessors_return_defaults_when_inactive() {
    let c = core(false);
    assert_eq!(c.get_game_speed_multiplier(), 1.0);
    assert_eq!(c.get_loop5_released_ep(), 17);
    assert!(!c.is_invincible_player_hp());
    assert_eq!(c.get_debug_mh_len(), 0);
    assert_eq!(c.get_debug_mh_spawn_mult_pct(), 100);
    assert_eq!(c.debug_replay_speed(), 1);
    assert_eq!(c.get_synth_ui(), "legacy");
    // Squad and density-expand default to ENABLED when gated off.
    assert!(c.is_squad_enabled());
    assert!(c.is_zako_density_expand_enabled());
}

#[test]
fn gated_accessors_clamp_and_transform() {
    let mut c = core(true);
    c.data.speed_game_multiplier = 99.0;
    assert_eq!(c.get_game_speed_multiplier(), 10.0);
    c.data.speed_game_multiplier = 0.01;
    assert_eq!(c.get_game_speed_multiplier(), 0.1);
    c.data.loop5_released_ep = 3;
    assert_eq!(c.get_loop5_released_ep(), 14);
    c.data.dbg_mh_len = 100;
    assert_eq!(c.get_debug_mh_len(), 160, "mh len clamps into [160, 800]");
    c.data.dbg_mh_island_gap = 4;
    assert_eq!(c.get_debug_mh_island_gap(), 8);
    c.data.dbg_start_acme_lv = -5;
    assert_eq!(c.get_debug_start_acme_lv(), -1, "negative acme lv reads -1");
    c.data.dbg_start_acme_lv = 250;
    assert_eq!(c.get_debug_start_acme_lv(), 99);
    c.data.debug_start_floor = 99;
    assert_eq!(c.get_debug_start_floor(), 14);
    c.data.debug_start_floor = 0;
    assert_eq!(c.get_debug_start_floor(), 0);
    c.data.debug_field_len_max = 10;
    assert_eq!(c.get_debug_field_len_max(), 50);
    c.data.debug_field_len_max = 0;
    assert_eq!(c.get_debug_field_len_max(), 0);
}

#[test]
fn swarm_accessors_gate_on_input_only() {
    // Noise-swarm getters follow NoiseSwarmCfgOn (input active),
    // not the full harness gate.
    let mut c = AutoPlayConfigCore::new(AutoPlayConfigData::default(), false, true);
    c.data.dbg_noise_swarm = 1;
    c.data.dbg_noise_swarm_hands = 42;
    assert!(c.is_debug_noise_swarm_auto());
    assert_eq!(c.get_debug_noise_swarm_hands(), 42);
    assert!(c.noise_swarm_cfg_on());
    assert!(c.mh_active());
    // Standard getters stay gated off.
    assert_eq!(c.get_debug_mh_len(), 0);
    let c2 = AutoPlayConfigCore::new(AutoPlayConfigData::default(), true, false);
    assert!(!c2.mh_active());
    assert_eq!(c2.get_debug_noise_swarm_hands(), 0);
}

#[test]
fn skip_tables_and_force_end_normalisation() {
    let mut c = core(true);
    c.data.skip_boss_noise = true;
    c.data.stage_skip_red = true;
    assert!(c.is_skip_battle("boss_noise", None));
    assert!(c.is_skip_battle("zako", Some("red")));
    assert!(!c.is_skip_battle("zako", Some("yellow")));
    assert!(!c.is_skip_battle("unknown", None));
    c.data.skip_pinball = true;
    assert!(c.is_skip_trap("pinball"));
    assert!(!c.is_skip_trap("lever_escape"));
    // Force-end: D normalises, abolished codes vanish with the
    // abolished flag set, unknown values vanish silently.
    c.data.dbg_loop5_force_end = "D".to_string();
    assert_eq!(c.get_dbg_loop5_force_end(), "D0");
    c.data.dbg_loop5_force_end = "A2".to_string();
    assert_eq!(c.get_dbg_loop5_force_end(), "");
    assert!(AutoPlayConfigCore::dbg_loop5_force_end_is_abolished("A2"));
    assert!(!AutoPlayConfigCore::dbg_loop5_force_end_is_abolished("Q"));
    c.data.dbg_loop5_force_end = "D1".to_string();
    assert_eq!(c.get_dbg_loop5_force_end(), "D1");
}

#[test]
fn battle_mode_warns_once_per_unknown_value() {
    let mut c = core(true);
    c.data.battle_mode = "fight".to_string();
    assert_eq!(c.get_battle_mode(), ("fight".to_string(), None));
    c.data.battle_mode = "auto".to_string();
    assert_eq!(c.get_battle_mode(), (String::new(), None));
    c.data.battle_mode = "weird".to_string();
    let (mode, warn) = c.get_battle_mode();
    assert_eq!(mode, "");
    assert_eq!(warn, Some("weird".to_string()));
    let (_, warn) = c.get_battle_mode();
    assert_eq!(warn, None, "same unknown value warns once");
    c.data.battle_mode = "odd".to_string();
    let (_, warn) = c.get_battle_mode();
    assert_eq!(warn, Some("odd".to_string()));
}

#[test]
fn box_reset_and_summon_overrides() {
    let mut c = core(true);
    c.data.dbg_study_lv = " 12 ".to_string();
    assert_eq!(c.debug_box_reset_str("dbg_study_lv"), "12");
    assert_eq!(c.debug_box_reset_str("nope"), "");
    c.data.dbg_h_tama = 5;
    assert_eq!(c.debug_box_reset_int("dbg_h_tama"), 5);
    assert_eq!(c.debug_box_reset_int("nope"), -1);
    assert_eq!(c.get_dbg_summon_skill_overrides(), None);
    c.data.dbg_summon_skill_overrides = vec!["a".to_string()];
    assert_eq!(
        c.get_dbg_summon_skill_overrides(),
        Some(vec!["a".to_string()])
    );
    let off = core(false);
    assert_eq!(off.get_dbg_summon_skill_overrides(), None);
}

#[test]
fn record_replay_rules_and_toggle() {
    let mut c = core(true);
    assert!(
        c.should_record_replay(false, false, true),
        "non-dev always records"
    );
    assert!(!c.should_record_replay(true, false, true), "save off wins");
    assert!(
        c.should_record_replay(false, true, false),
        "dev without config records"
    );
    c.data.replay_record = false;
    assert!(!c.should_record_replay(false, true, true));
    assert!(c.toggle_replay_record(), "toggle returns the new value");
    assert!(!c.toggle_replay_record());
    // Force tier is suppressed while a replay runs.
    c.data.dbg_force_tier = 3;
    assert_eq!(c.debug_force_tier(true), 0);
    assert_eq!(c.debug_force_tier(false), 3);
    // Screen size defaults per axis.
    assert_eq!(c.screen_size(), (1920, 1080));
    c.data.screen_w = 800;
    assert_eq!(c.screen_size(), (800, 1080));
    assert_eq!(core(false).screen_size(), (0, 0));
}

#[test]
fn replay_logic_knobs_golden_strings() {
    // Fully gated off: every gated getter falls to its default
    // and the skip block collapses to "-".
    let c = core(false);
    assert_eq!(
        c.replay_logic_knobs(),
        "start_floor:0,noise_stage:0,boss_hp_pct:100,inv_hp:0,inv_grab:0,speed:1,skip:-,field_verify:0,theme:0/0,dual:0,cuffs:0,stray:,start_key:0,rings:0,no_clear:0,slow_lv:0,wave:"
    );
    // Active with defaults: skip flags render as twelve 0s.
    let c = core(true);
    assert_eq!(
        c.replay_logic_knobs(),
        "start_floor:0,noise_stage:0,boss_hp_pct:100,inv_hp:0,inv_grab:0,speed:1,skip:000000000000,field_verify:0,theme:0/0,dual:0,cuffs:0,stray:,start_key:0,rings:0,no_clear:0,slow_lv:0,wave:"
    );
    // Conditional keys appear only when non-default.
    let mut c = core(true);
    c.data.skip_zako = true;
    c.data.dbg_elite_hp_percent = 55;
    c.data.speed_game_multiplier = 1.5;
    c.data.dbg_zetcho_activate = "a,b".to_string();
    let knobs = c.replay_logic_knobs();
    assert!(knobs.contains(",elite_hp_pct:55,"), "{knobs}");
    assert!(knobs.contains(",speed:1.5,"), "{knobs}");
    assert!(knobs.contains("skip:100000000000"), "{knobs}");
    assert!(knobs.ends_with(",zetcho:a/b"), "{knobs}");
}

#[test]
fn reserve_effective_event_shape() {
    let ev = AutoPlayConfigCore::append_reserve_effective(true, [1, 2, 3, 4, 5, 6, 7, 8], "reload")
        .unwrap();
    assert_eq!(ev.0, "RESERVE_EFFECTIVE");
    assert_eq!(ev.1.len(), 9);
    assert_eq!(ev.1[0], ("hitback", "1".to_string()));
    assert_eq!(ev.1[8], ("at", "reload".to_string()));
    assert!(AutoPlayConfigCore::append_reserve_effective(false, [0; 8], "x").is_none());
}
