//! Pass-3 adaptation of `AutoPlayConfig` (comprehension map:
//! `MAJI-0551-COMPREHENSION-PASS3-20261227.md`): the config
//! `Data` values with their C# field initializers, and the gated
//! accessor surface.
//!
//! The original's gate — config singleton present, input
//! singleton present, input active — is modelled as the single
//! `harness_active` flag the host computes; the noise-swarm
//! accessors gate on `input_active` alone, as in the original
//! (`NoiseSwarmCfgOn`), and so do the monster-house accessors
//! (`MhActive`). String fields are never null in this
//! model: JsonUtility's `?? ""` coalesces and empty checks behave
//! identically over the empty string.
//!
//! Not here (host concerns, named in the crate ledger): the
//! config file lifecycle (`Setup`/`Initialize`/`CheckHotReload`/
//! `TryLoad` — file IO, mtime watching, JsonUtility parsing, and
//! the one-shot debug commands that mutate live game state).

/// The `AutoPlayConfig.Data` values, field for field, with
/// the C# initializers as defaults.
#[derive(Debug, Clone)]
pub struct AutoPlayConfigData {
    pub skip_zako: bool,
    pub skip_elite: bool,
    pub skip_boss_box: bool,
    pub skip_boss_sphink: bool,
    pub skip_boss_noise: bool,
    pub skip_lever_escape: bool,
    pub skip_fuck_mode: bool,
    pub skip_pinball: bool,
    pub skip_pera_pera: bool,
    pub stage_skip_red: bool,
    pub stage_skip_yellow: bool,
    pub stage_skip_mixed: bool,
    pub speed_game_multiplier: f32,
    pub speed_adv_auto_advance: bool,
    pub speed_adv_auto_advance_wait: i32,
    pub invincible_hp: bool,
    pub invincible_grab: bool,
    pub seal_dream13: bool,
    pub release_jailbreak_cap: bool,
    pub loop5_released_ep: i32,
    pub dbg_loop5_friend_mask: i32,
    pub dbg_loop5_force_end: String,
    pub dbg_link_all: bool,
    pub dbg_chaos_true_route: bool,
    pub dbg_loop5_rematch_direct: bool,
    pub dbg_loop5_s22_magic_key: i32,
    pub dbg_loop5_koharu_found: bool,
    pub dbg_loop5_koharu_circle: i32,
    pub dbg_loop5_f14_magic_key: i32,
    pub dbg_loop5_f14_no_dark: bool,
    pub dbg_loop5_f14_taken_at_sec: i32,
    pub dbg_loop5_f14_taken_limit_sec: i32,
    pub dbg_latch_any_phase: bool,
    pub dbg_paizuri_boss_uv_x: f32,
    pub dbg_note_spread: i32,
    pub dbg_handbook_discover: i32,
    pub dbg_note_reveal: i32,
    pub dbg_paizuri_arina_y: f32,
    pub synth_ui: String,
    pub synth_ui_pitch: i32,
    pub ui_style: String,
    pub synth_ui_width: i32,
    pub auto_walk_to_goal: bool,
    pub dbg_show_key_gain_in_initial_summon: bool,
    pub dbg_summon_skill_overrides: Vec<String>,
    pub auto_walk_legacy_routing: bool,
    pub auto_walk_dropitem_fallback: bool,
    pub slow_circle_hp_threshold_ratio: f32,
    pub camp_leash: i32,
    pub camp_avoid_scale: f32,
    pub goal_rush_hp_ratio: f32,
    pub spirit_lure: bool,
    pub hole_push: bool,
    pub hole_push_range: f32,
    pub crouch_fire: bool,
    pub crouch_fire_range: f32,
    pub crouch_fire_safe: f32,
    pub crouch_fire_fast_speed: f32,
    pub crouch_fire_fast_radius: f32,
    pub spirit_charge_target: f32,
    pub camp_drain_hp_floor: f32,
    pub ring_unseal_min_deck_lv: i32,
    pub patrol_radius_ratio: f32,
    pub patrol_period: i32,
    pub bullet_dodge_radius: f32,
    pub zako_contact_band: f32,
    pub ink_box_clear_radius: f32,
    pub boss_siege_dist: f32,
    pub noise_wedge: bool,
    pub boss_windup_flee: bool,
    pub boss_avoid_margin: f32,
    pub boss_avoid_margin_danger: f32,
    pub ring_avoid_radius: f32,
    pub debug_start_floor: i32,
    pub debug_add_drop_buff: i32,
    pub debug_add_speed_units: i32,
    pub debug_add_hitstop_units: i32,
    pub debug_add_hitback_units: i32,
    pub debug_add_hp_units: i32,
    pub debug_add_pull_units: i32,
    pub debug_add_cooltime_units: i32,
    pub debug_add_stuck_units: i32,
    pub debug_add_seikan_units: i32,
    pub debug_boss_hp_rate: i32,
    pub debug_gatekeeper_boss_floor: bool,
    pub dbg_mh_floor: i32,
    pub dbg_mh_len: i32,
    pub dbg_mh_chain: i32,
    pub dbg_mh_spawn_side: i32,
    pub dbg_mh_all_holes: bool,
    pub dbg_mh_traps: i32,
    pub dbg_mh_trap_kind: i32,
    pub dbg_mh_spawn_mult_pct: i32,
    pub dbg_mh_clear_traps: bool,
    pub dbg_mh_shrink_per_min: i32,
    pub dbg_mh_len_min: i32,
    pub dbg_mh_shot_alive: i32,
    pub dbg_mh_gatekeeper: bool,
    pub dbg_mh_gk_time_pct: i32,
    pub dbg_mh_island: bool,
    pub dbg_mh_island_trigger: i32,
    pub dbg_mh_island_at: i32,
    pub dbg_mh_island_share_pct: i32,
    pub dbg_mh_island_pool: i32,
    pub dbg_mh_island_pool_phase: i32,
    pub dbg_mh_island_pool_link_add: i32,
    pub dbg_mh_island_gap: i32,
    pub dbg_mh_island_warn_sec: i32,
    pub dbg_start_acme_lv: i32,
    pub debug_battle_start_magic_key: i32,
    pub debug_seiheki_crit_pct: i32,
    pub dbg_seikan_unit_pct: i32,
    pub dbg_seikan_unit_cap: i32,
    pub dbg_magiiki_seikan_pow: i32,
    pub dbg_enemy_evade_permille: i32,
    pub dbg_enemy_pass_through: i32,
    pub dbg_defense_hitback: i32,
    pub dbg_enemy_pass_repulse_permille: i32,
    pub dbg_enemy_evade_accel: i32,
    pub dbg_enemy_evade_accel_permille: i32,
    pub dbg_enemy_evade_accel_ds: i32,
    pub debug_seiheki_crit_kind: String,
    pub debug_field_verify: bool,
    pub debug_field_passage: i32,
    pub debug_field_zako_clamp: i32,
    pub debug_field_len_max: i32,
    pub debug_field_dock: i32,
    pub debug_field_dock_gap: i32,
    pub debug_field_dock_speed: i32,
    pub debug_spawn_cluster_deg: i32,
    pub debug_spawn_cluster_sep: i32,
    pub debug_squad_mode: i32,
    pub debug_zako_density_expand: i32,
    pub debug_play_bgm: String,
    pub debug_play_adv: String,
    pub debug_boss_defeat: String,
    pub debug_clear_floor: String,
    pub dbg_adv_clip_shader: String,
    pub debug_sadv_bg: String,
    pub debug_play_sadv: String,
    pub dbg_adv_clip_nugi: i32,
    pub dbg_adv_clip_haitenai: i32,
    pub debug_zako_density_area: i32,
    pub debug_slowcircle_lv: i32,
    pub dbg_boss_floor_traps: i32,
    pub debug_wave_pattern: String,
    pub debug_wall_stop_dist: i32,
    pub debug_field_main_theme: i32,
    pub debug_field_sub_theme: i32,
    pub debug_field_cam_fit_pct: i32,
    pub debug_field_cam_multi_x100: i32,
    pub debug_field_cam_size_max_x100: i32,
    pub dbg_chaos_shuffle_preview: bool,
    pub dbg_chaos_dual_circle: bool,
    pub dbg_noise_stage: i32,
    pub dbg_boss_hp_percent: i32,
    pub dbg_zako_lv_cap: i32,
    pub dbg_elite_hp_percent: i32,
    pub dbg_player_damage_x: i32,
    pub dbg_noise_cone_turn_blend: i32,
    pub dbg_noise_clash_dist: i32,
    pub dbg_noise_e_split: i32,
    pub dbg_noise_e_split_trait: i32,
    pub dbg_noise_e_rescue: i32,
    pub dbg_blind_witch_showcase: i32,
    pub dbg_noise_e_girl_pull_speed: i32,
    pub dbg_noise_e_fuck_cancel: i32,
    pub dbg_noise_counter_permille: i32,
    pub dbg_noise_e_capture: i32,
    pub dbg_noise_e_fuse: i32,
    pub dbg_noise_e_force_win: i32,
    pub dbg_noise_swarm: i32,
    pub dbg_noise_swarm_hands: i32,
    pub dbg_noise_swarm_spawn: i32,
    pub dbg_noise_swarm_interval: i32,
    pub dbg_noise_swarm_alive_max: i32,
    pub dbg_noise_swarm_radius: i32,
    pub dbg_noise_swarm_kind: i32,
    pub dbg_noise_swarm_field: i32,
    pub dbg_noise_swarm_hands_step: i32,
    pub dbg_noise_swarm_hands_per_lv: i32,
    pub dbg_noise_swarm_kills_per_lv: i32,
    pub dbg_noise_swarm_lv_cap: i32,
    pub dbg_noise_swarm_lv_sec: i32,
    pub dbg_noise_swarm_magi_stop_sec: i32,
    pub dbg_noise_swarm_fuck_mult: i32,
    pub dbg_noise_swarm_fuck_lv_step: i32,
    pub dbg_noise_swarm_bf_push: i32,
    pub dbg_noise_swarm_heavy_start_pct: i32,
    pub dbg_noise_swarm_heavy_full_lv: i32,
    pub dbg_noise_swarm_mix_t1: i32,
    pub dbg_noise_swarm_mix_t2: i32,
    pub dbg_noise_swarm_mix_mid_base: i32,
    pub dbg_noise_swarm_mix_mid_arrow: i32,
    pub dbg_noise_swarm_mix_late_base: i32,
    pub dbg_noise_swarm_mix_late_arrow: i32,
    pub dbg_noise_swarm_mix_late_guard: i32,
    pub dbg_noise_swarm_guard_cap: i32,
    pub dbg_mes_stop_force_off_sec: i32,
    pub dbg_autowalk_hold_through_mes_stop: bool,
    pub dbg_pull_anchor: bool,
    pub dbg_pull_anchor_speed: i32,
    pub dbg_third_circle_down: bool,
    pub dbg_extra_handcuffs: i32,
    pub dbg_goal_dir_deg: i32,
    pub dbg_sub_shrink_fast: i32,
    pub dbg_rings_unsealed: bool,
    pub dbg_stray_hand_id: String,
    pub dbg_start_magic_key: i32,
    pub dbg_zetcho_activate: String,
    pub deterministic_seed: i32,
    pub input_record: bool,
    pub input_record_run: bool,
    pub det_render_fps: i32,
    pub ignore_real_mouse: bool,
    pub screen_w: i32,
    pub screen_h: i32,
    pub safe_inset_l: i32,
    pub safe_inset_r: i32,
    pub guide_enable: bool,
    pub touch_ui_force: bool,
    pub survey_enable: bool,
    pub replay_record: bool,
    pub debug_replay_reverse_rolls: bool,
    pub debug_replay_stop: bool,
    pub debug_replay_play: String,
    pub debug_replay_pause: bool,
    pub debug_replay_seek_cancel: bool,
    pub debug_replay_speed: i32,
    pub debug_replay_share_export: String,
    pub debug_replay_share_play: String,
    pub debug_replay_share_force_defeat_stage: String,
    pub debug_replay_share_allow_dev_data: bool,
    pub debug_replay_migrate: bool,
    pub replay_share_endpoint_override: String,
    pub report_endpoint_override: String,
    pub save_backup_root: String,
    pub save_backup_use_product_root: bool,
    pub replay_share_upload_enabled: bool,
    pub replay_share_feedback_enabled: bool,
    pub replay_share_borrow_enabled: bool,
    pub debug_set_defeat_streak: String,
    pub debug_jailbreak_decl: String,
    pub debug_loop_counter: i32,
    pub dbg_inmon_lv: i32,
    pub dbg_grant_seiheki: String,
    pub dbg_tier_cleared: String,
    pub dbg_zetcho_reveal: String,
    pub dbg_tier_notified: String,
    pub dbg_force_tier: i32,
    pub dbg_tier_seed_pending: i32,
    pub dbg_tier_last_pick: String,
    pub dbg_tier_uncleared: String,
    pub dbg_chaos_boss_first: i32,
    pub dbg_chaos_leap_floor: i32,
    pub dbg_box_reset_used: String,
    pub dbg_box_empty: String,
    pub dbg_seiheki_copies: String,
    pub dbg_study_lv: String,
    pub dbg_h_tama: i32,
    pub dbg_chaos_sticks: i32,
    pub dbg_loop5_end_seen: i32,
    pub dbg_facility_bits: i32,
    pub dbg_gray_best: i32,
    pub dbg_ink_bottle_got: i32,
    pub dbg_magic_key_cap_got: i32,
    pub dbg_seiheki_slot2_got: i32,
    pub auto_walk_shadow_log: bool,
    pub battle_mode: String,
    pub tactic_overrides: String,
    pub auto_walk_target: String,
    pub dbg_no_floor_clear: bool,
    pub deterministic_advance: bool,
    pub dbg_hide_adv_ui: bool,
    pub dbg_hide_field_markers: bool,
    pub dbg_show_field_markers: bool,
}

impl Default for AutoPlayConfigData {
    fn default() -> Self {
        AutoPlayConfigData {
            skip_zako: false,
            skip_elite: false,
            skip_boss_box: false,
            skip_boss_sphink: false,
            skip_boss_noise: false,
            skip_lever_escape: false,
            skip_fuck_mode: false,
            skip_pinball: false,
            skip_pera_pera: false,
            stage_skip_red: false,
            stage_skip_yellow: false,
            stage_skip_mixed: false,
            speed_game_multiplier: 1.0,
            speed_adv_auto_advance: false,
            speed_adv_auto_advance_wait: 30,
            invincible_hp: false,
            invincible_grab: false,
            seal_dream13: false,
            release_jailbreak_cap: false,
            loop5_released_ep: 17,
            dbg_loop5_friend_mask: -1,
            dbg_loop5_force_end: String::from(""),
            dbg_link_all: false,
            dbg_chaos_true_route: false,
            dbg_loop5_rematch_direct: false,
            dbg_loop5_s22_magic_key: -1,
            dbg_loop5_koharu_found: false,
            dbg_loop5_koharu_circle: -1,
            dbg_loop5_f14_magic_key: -1,
            dbg_loop5_f14_no_dark: false,
            dbg_loop5_f14_taken_at_sec: 0,
            dbg_loop5_f14_taken_limit_sec: 0,
            dbg_latch_any_phase: false,
            dbg_paizuri_boss_uv_x: -1.0,
            dbg_note_spread: 0,
            dbg_handbook_discover: 0,
            dbg_note_reveal: 0,
            dbg_paizuri_arina_y: -1.0,
            synth_ui: String::from("legacy"),
            synth_ui_pitch: 0,
            ui_style: String::from(""),
            synth_ui_width: 0,
            auto_walk_to_goal: false,
            dbg_show_key_gain_in_initial_summon: false,
            dbg_summon_skill_overrides: Vec::new(),
            auto_walk_legacy_routing: false,
            auto_walk_dropitem_fallback: true,
            slow_circle_hp_threshold_ratio: 0.5,
            camp_leash: 50,
            camp_avoid_scale: 0.2,
            goal_rush_hp_ratio: -1.0,
            spirit_lure: false,
            hole_push: false,
            hole_push_range: 90.0,
            crouch_fire: false,
            crouch_fire_range: 110.0,
            crouch_fire_safe: 22.0,
            crouch_fire_fast_speed: 0.3,
            crouch_fire_fast_radius: 90.0,
            spirit_charge_target: 1.33,
            camp_drain_hp_floor: 0.4,
            ring_unseal_min_deck_lv: 0,
            patrol_radius_ratio: 0.7,
            patrol_period: 180,
            bullet_dodge_radius: 70.0,
            zako_contact_band: 12.0,
            ink_box_clear_radius: 0.0,
            boss_siege_dist: 0.0,
            noise_wedge: false,
            boss_windup_flee: false,
            boss_avoid_margin: 40.0,
            boss_avoid_margin_danger: 120.0,
            ring_avoid_radius: 0.0,
            debug_start_floor: 0,
            debug_add_drop_buff: -1,
            debug_add_speed_units: -1,
            debug_add_hitstop_units: -1,
            debug_add_hitback_units: -1,
            debug_add_hp_units: -1,
            debug_add_pull_units: -1,
            debug_add_cooltime_units: -1,
            debug_add_stuck_units: -1,
            debug_add_seikan_units: -1,
            debug_boss_hp_rate: -1,
            debug_gatekeeper_boss_floor: false,
            dbg_mh_floor: 0,
            dbg_mh_len: 0,
            dbg_mh_chain: 0,
            dbg_mh_spawn_side: 0,
            dbg_mh_all_holes: false,
            dbg_mh_traps: 0,
            dbg_mh_trap_kind: 0,
            dbg_mh_spawn_mult_pct: 100,
            dbg_mh_clear_traps: false,
            dbg_mh_shrink_per_min: 0,
            dbg_mh_len_min: 0,
            dbg_mh_shot_alive: 0,
            dbg_mh_gatekeeper: false,
            dbg_mh_gk_time_pct: 100,
            dbg_mh_island: false,
            dbg_mh_island_trigger: 0,
            dbg_mh_island_at: 60,
            dbg_mh_island_share_pct: 30,
            dbg_mh_island_pool: 0,
            dbg_mh_island_pool_phase: 0,
            dbg_mh_island_pool_link_add: 0,
            dbg_mh_island_gap: 120,
            dbg_mh_island_warn_sec: 5,
            dbg_start_acme_lv: -1,
            debug_battle_start_magic_key: -1,
            debug_seiheki_crit_pct: -1,
            dbg_seikan_unit_pct: -1,
            dbg_seikan_unit_cap: -1,
            dbg_magiiki_seikan_pow: -1,
            dbg_enemy_evade_permille: 0,
            dbg_enemy_pass_through: 0,
            dbg_defense_hitback: 0,
            dbg_enemy_pass_repulse_permille: 0,
            dbg_enemy_evade_accel: 0,
            dbg_enemy_evade_accel_permille: 0,
            dbg_enemy_evade_accel_ds: 0,
            debug_seiheki_crit_kind: String::from(""),
            debug_field_verify: false,
            debug_field_passage: 0,
            debug_field_zako_clamp: 0,
            debug_field_len_max: 0,
            debug_field_dock: 0,
            debug_field_dock_gap: 0,
            debug_field_dock_speed: 0,
            debug_spawn_cluster_deg: -1,
            debug_spawn_cluster_sep: -1,
            debug_squad_mode: 1,
            debug_zako_density_expand: 1,
            debug_play_bgm: String::from(""),
            debug_play_adv: String::from(""),
            debug_boss_defeat: String::from(""),
            debug_clear_floor: String::from(""),
            dbg_adv_clip_shader: String::from(""),
            debug_sadv_bg: String::from(""),
            debug_play_sadv: String::from(""),
            dbg_adv_clip_nugi: -1,
            dbg_adv_clip_haitenai: -1,
            debug_zako_density_area: 0,
            debug_slowcircle_lv: 0,
            dbg_boss_floor_traps: 0,
            debug_wave_pattern: String::from(""),
            debug_wall_stop_dist: 0,
            debug_field_main_theme: 0,
            debug_field_sub_theme: 0,
            debug_field_cam_fit_pct: 60,
            debug_field_cam_multi_x100: 0,
            debug_field_cam_size_max_x100: 0,
            dbg_chaos_shuffle_preview: false,
            dbg_chaos_dual_circle: false,
            dbg_noise_stage: 0,
            dbg_boss_hp_percent: 100,
            dbg_zako_lv_cap: 0,
            dbg_elite_hp_percent: 100,
            dbg_player_damage_x: 1,
            dbg_noise_cone_turn_blend: 0,
            dbg_noise_clash_dist: 0,
            dbg_noise_e_split: 0,
            dbg_noise_e_split_trait: 0,
            dbg_noise_e_rescue: 0,
            dbg_blind_witch_showcase: 0,
            dbg_noise_e_girl_pull_speed: 0,
            dbg_noise_e_fuck_cancel: 0,
            dbg_noise_counter_permille: 0,
            dbg_noise_e_capture: 0,
            dbg_noise_e_fuse: 0,
            dbg_noise_e_force_win: 0,
            dbg_noise_swarm: 0,
            dbg_noise_swarm_hands: 0,
            dbg_noise_swarm_spawn: 0,
            dbg_noise_swarm_interval: 0,
            dbg_noise_swarm_alive_max: 0,
            dbg_noise_swarm_radius: 0,
            dbg_noise_swarm_kind: 0,
            dbg_noise_swarm_field: 0,
            dbg_noise_swarm_hands_step: 0,
            dbg_noise_swarm_hands_per_lv: 0,
            dbg_noise_swarm_kills_per_lv: 0,
            dbg_noise_swarm_lv_cap: 0,
            dbg_noise_swarm_lv_sec: 0,
            dbg_noise_swarm_magi_stop_sec: 0,
            dbg_noise_swarm_fuck_mult: 0,
            dbg_noise_swarm_fuck_lv_step: 0,
            dbg_noise_swarm_bf_push: 0,
            dbg_noise_swarm_heavy_start_pct: 0,
            dbg_noise_swarm_heavy_full_lv: 0,
            dbg_noise_swarm_mix_t1: 0,
            dbg_noise_swarm_mix_t2: 0,
            dbg_noise_swarm_mix_mid_base: 0,
            dbg_noise_swarm_mix_mid_arrow: 0,
            dbg_noise_swarm_mix_late_base: 0,
            dbg_noise_swarm_mix_late_arrow: 0,
            dbg_noise_swarm_mix_late_guard: 0,
            dbg_noise_swarm_guard_cap: 0,
            dbg_mes_stop_force_off_sec: 0,
            dbg_autowalk_hold_through_mes_stop: false,
            dbg_pull_anchor: false,
            dbg_pull_anchor_speed: 100,
            dbg_third_circle_down: false,
            dbg_extra_handcuffs: 0,
            dbg_goal_dir_deg: -1,
            dbg_sub_shrink_fast: 0,
            dbg_rings_unsealed: false,
            dbg_stray_hand_id: String::from(""),
            dbg_start_magic_key: 0,
            dbg_zetcho_activate: String::from(""),
            deterministic_seed: 0,
            input_record: false,
            input_record_run: false,
            det_render_fps: 0,
            ignore_real_mouse: false,
            screen_w: 0,
            screen_h: 0,
            safe_inset_l: 0,
            safe_inset_r: 0,
            guide_enable: false,
            touch_ui_force: false,
            survey_enable: false,
            replay_record: true,
            debug_replay_reverse_rolls: false,
            debug_replay_stop: false,
            debug_replay_play: String::from(""),
            debug_replay_pause: false,
            debug_replay_seek_cancel: false,
            debug_replay_speed: 0,
            debug_replay_share_export: String::from(""),
            debug_replay_share_play: String::from(""),
            debug_replay_share_force_defeat_stage: String::from(""),
            debug_replay_share_allow_dev_data: false,
            debug_replay_migrate: false,
            replay_share_endpoint_override: String::from(""),
            report_endpoint_override: String::from(""),
            save_backup_root: String::from(""),
            save_backup_use_product_root: false,
            replay_share_upload_enabled: false,
            replay_share_feedback_enabled: false,
            replay_share_borrow_enabled: false,
            debug_set_defeat_streak: String::from(""),
            debug_jailbreak_decl: String::from(""),
            debug_loop_counter: -1,
            dbg_inmon_lv: -1,
            dbg_grant_seiheki: String::from(""),
            dbg_tier_cleared: String::from(""),
            dbg_zetcho_reveal: String::from(""),
            dbg_tier_notified: String::from(""),
            dbg_force_tier: 0,
            dbg_tier_seed_pending: -1,
            dbg_tier_last_pick: String::from(""),
            dbg_tier_uncleared: String::from(""),
            dbg_chaos_boss_first: -1,
            dbg_chaos_leap_floor: -1,
            dbg_box_reset_used: String::from(""),
            dbg_box_empty: String::from(""),
            dbg_seiheki_copies: String::from(""),
            dbg_study_lv: String::from(""),
            dbg_h_tama: -1,
            dbg_chaos_sticks: -1,
            dbg_loop5_end_seen: -1,
            dbg_facility_bits: -1,
            dbg_gray_best: -1,
            dbg_ink_bottle_got: -1,
            dbg_magic_key_cap_got: -1,
            dbg_seiheki_slot2_got: -1,
            auto_walk_shadow_log: false,
            battle_mode: String::from(""),
            tactic_overrides: String::from(""),
            auto_walk_target: String::from(""),
            dbg_no_floor_clear: false,
            deterministic_advance: false,
            dbg_hide_adv_ui: false,
            dbg_hide_field_markers: false,
            dbg_show_field_markers: false,
        }
    }
}

/// The config accessor core: the data plus the gate state the
/// host supplies per call frame.
#[derive(Debug, Clone)]
pub struct AutoPlayConfigCore {
    pub data: AutoPlayConfigData,
    /// Config singleton present && input singleton present &&
    /// input active (the standard accessor gate).
    pub harness_active: bool,
    /// Input singleton present && active (the `MhActive` /
    /// `NoiseSwarmCfgOn` gate).
    pub input_active: bool,
    warned_unknown_battle_mode: String,
}

impl AutoPlayConfigCore {
    pub fn new(data: AutoPlayConfigData, harness_active: bool, input_active: bool) -> Self {
        AutoPlayConfigCore {
            data,
            harness_active,
            input_active,
            warned_unknown_battle_mode: String::new(),
        }
    }

    /// `GetGameSpeedMultiplier`.
    pub fn get_game_speed_multiplier(&self) -> f32 {
        if !self.harness_active {
            return 1.0;
        }
        self.data.speed_game_multiplier.clamp(0.1, 10.0)
    }

    /// `IsInvinciblePlayerHp`.
    pub fn is_invincible_player_hp(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.invincible_hp
    }

    /// `IsSealDream13`.
    pub fn is_seal_dream13(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.seal_dream13
    }

    /// `IsReleaseJailbreakCap`.
    pub fn is_release_jailbreak_cap(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.release_jailbreak_cap
    }

    /// `GetLoop5ReleasedEp`.
    pub fn get_loop5_released_ep(&self) -> i32 {
        if !self.harness_active {
            return 17;
        }
        self.data.loop5_released_ep.clamp(14, 17)
    }

    /// `GetDbgLoop5FriendMask`.
    pub fn get_dbg_loop5_friend_mask(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.dbg_loop5_friend_mask
    }

    /// `IsDbgChaosTrueRoute`.
    pub fn is_dbg_chaos_true_route(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.dbg_chaos_true_route
    }

    /// `IsDbgLoop5KoharuFound`.
    pub fn is_dbg_loop5_koharu_found(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.dbg_loop5_koharu_found
    }

    /// `GetDebugLoop5KoharuCircle`.
    pub fn get_debug_loop5_koharu_circle(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.dbg_loop5_koharu_circle
    }

    /// `GetDebugLoop5F14MagicKey`.
    pub fn get_debug_loop5_f14_magic_key(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.dbg_loop5_f14_magic_key
    }

    /// `IsDebugLoop5F14NoDark`.
    pub fn is_debug_loop5_f14_no_dark(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.dbg_loop5_f14_no_dark
    }

    /// `GetDebugLoop5F14TakenAtSec`.
    pub fn get_debug_loop5_f14_taken_at_sec(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_loop5_f14_taken_at_sec
    }

    /// `GetDebugLoop5F14TakenLimitSec`.
    pub fn get_debug_loop5_f14_taken_limit_sec(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_loop5_f14_taken_limit_sec
    }

    /// `GetDebugLoop5S22MagicKey`.
    pub fn get_debug_loop5_s22_magic_key(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.dbg_loop5_s22_magic_key
    }

    /// `IsDbgLoop5RematchDirect`.
    pub fn is_dbg_loop5_rematch_direct(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.dbg_loop5_rematch_direct
    }

    /// `IsDbgLinkAll`.
    pub fn is_dbg_link_all(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.dbg_link_all
    }

    /// `IsInvinciblePlayerGrab`.
    pub fn is_invincible_player_grab(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.invincible_grab
    }

    /// `IsLatchAnyPhase`.
    pub fn is_latch_any_phase(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.dbg_latch_any_phase
    }

    /// `GetUiStyle`.
    pub fn get_ui_style(&self) -> String {
        if !self.harness_active {
            return String::new();
        }
        self.data.ui_style.clone()
    }

    /// `GetSynthUiPitch`.
    pub fn get_synth_ui_pitch(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.synth_ui_pitch
    }

    /// `GetSynthUiWidth`.
    pub fn get_synth_ui_width(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.synth_ui_width
    }

    /// `GetDebugHandbookDiscover`.
    pub fn get_debug_handbook_discover(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_handbook_discover
    }

    /// `GetDebugNoteSpread`.
    pub fn get_debug_note_spread(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_note_spread
    }

    /// `GetDebugNoteReveal`.
    pub fn get_debug_note_reveal(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_note_reveal
    }

    /// `GetPaizuriBossUvX`.
    pub fn get_paizuri_boss_uv_x(&self) -> f32 {
        if !self.harness_active {
            return -1.0;
        }
        self.data.dbg_paizuri_boss_uv_x
    }

    /// `GetPaizuriArinaY`.
    pub fn get_paizuri_arina_y(&self) -> f32 {
        if !self.harness_active {
            return -1.0;
        }
        self.data.dbg_paizuri_arina_y
    }

    /// `IsAutoWalkLegacyRouting`.
    pub fn is_auto_walk_legacy_routing(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.auto_walk_legacy_routing
    }

    /// `IsAutoWalkDropItemFallback`.
    pub fn is_auto_walk_drop_item_fallback(&self) -> bool {
        if !self.harness_active {
            return true;
        }
        self.data.auto_walk_dropitem_fallback
    }

    /// `IsDbgShowKeyGainInInitialSummon`.
    pub fn is_dbg_show_key_gain_in_initial_summon(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.dbg_show_key_gain_in_initial_summon
    }

    /// `IsDbgChaosShufflePreview`.
    pub fn is_dbg_chaos_shuffle_preview(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.dbg_chaos_shuffle_preview
    }

    /// `IsDbgHideFieldMarkers`.
    pub fn is_dbg_hide_field_markers(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.dbg_hide_field_markers
    }

    /// `IsDbgHideAdvUi`.
    pub fn is_dbg_hide_adv_ui(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.dbg_hide_adv_ui
    }

    /// `GetDebugAddDropBuff`.
    pub fn get_debug_add_drop_buff(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.debug_add_drop_buff
    }

    /// `GetDebugAddSpeedUnits`.
    pub fn get_debug_add_speed_units(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.debug_add_speed_units
    }

    /// `GetDebugBossHpRate`.
    pub fn get_debug_boss_hp_rate(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.debug_boss_hp_rate
    }

    /// `IsDebugGatekeeperBossFloor`.
    pub fn is_debug_gatekeeper_boss_floor(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.debug_gatekeeper_boss_floor
    }

    /// `GetDebugMhFloor`.
    pub fn get_debug_mh_floor(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_mh_floor.max(0)
    }

    /// `GetDebugMhLen`.
    pub fn get_debug_mh_len(&self) -> i32 {
        if !self.input_active || self.data.dbg_mh_len <= 0 {
            return 0;
        }
        self.data.dbg_mh_len.clamp(160, 800)
    }

    /// `GetDebugMhChain`.
    pub fn get_debug_mh_chain(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_mh_chain.clamp(0, 15)
    }

    /// `GetDebugMhSpawnSide`.
    pub fn get_debug_mh_spawn_side(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_mh_spawn_side.clamp(0, 1)
    }

    /// `IsDebugMhAllHoles`.
    pub fn is_debug_mh_all_holes(&self) -> bool {
        if !self.input_active {
            return false;
        }
        self.data.dbg_mh_all_holes
    }

    /// `GetDebugMhTraps`.
    pub fn get_debug_mh_traps(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_mh_traps.clamp(0, 20)
    }

    /// `GetDebugMhSpawnMultPct`.
    pub fn get_debug_mh_spawn_mult_pct(&self) -> i32 {
        if !self.input_active {
            return 100;
        }
        self.data.dbg_mh_spawn_mult_pct.clamp(10, 1000)
    }

    /// `IsDebugMhClearTraps`.
    pub fn is_debug_mh_clear_traps(&self) -> bool {
        if !self.input_active {
            return false;
        }
        self.data.dbg_mh_clear_traps
    }

    /// `GetDebugMhShrinkPerMin`.
    pub fn get_debug_mh_shrink_per_min(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_mh_shrink_per_min.clamp(0, 800)
    }

    /// `GetDebugMhLenMin`.
    pub fn get_debug_mh_len_min(&self) -> i32 {
        if !self.input_active {
            return 160;
        }
        self.data.dbg_mh_len_min.clamp(160, 800)
    }

    /// `GetDebugMhShotAlive`.
    pub fn get_debug_mh_shot_alive(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_mh_shot_alive.max(0)
    }

    /// `IsDebugMhGatekeeper`.
    pub fn is_debug_mh_gatekeeper(&self) -> bool {
        if !self.input_active {
            return false;
        }
        self.data.dbg_mh_gatekeeper
    }

    /// `GetDebugMhGkTimePct`.
    pub fn get_debug_mh_gk_time_pct(&self) -> i32 {
        if !self.input_active {
            return 100;
        }
        self.data.dbg_mh_gk_time_pct.clamp(10, 400)
    }

    /// `IsDebugMhIsland`.
    pub fn is_debug_mh_island(&self) -> bool {
        if !self.input_active {
            return false;
        }
        self.data.dbg_mh_island
    }

    /// `GetDebugMhIslandTrigger`.
    pub fn get_debug_mh_island_trigger(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_mh_island_trigger.clamp(0, 2)
    }

    /// `GetDebugMhIslandAt`.
    pub fn get_debug_mh_island_at(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_mh_island_at.max(0)
    }

    /// `GetDebugMhIslandSharePct`.
    pub fn get_debug_mh_island_share_pct(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_mh_island_share_pct.clamp(0, 100)
    }

    /// `GetDebugMhIslandPool`.
    pub fn get_debug_mh_island_pool(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_mh_island_pool.clamp(0, 200)
    }

    /// `GetDebugMhIslandPoolPhase`.
    pub fn get_debug_mh_island_pool_phase(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_mh_island_pool_phase.clamp(0, 2)
    }

    /// `GetDebugMhIslandPoolLinkAdd`.
    pub fn get_debug_mh_island_pool_link_add(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_mh_island_pool_link_add.clamp(0, 60)
    }

    /// `GetDebugMhIslandGap`.
    pub fn get_debug_mh_island_gap(&self) -> i32 {
        if !self.input_active {
            return 120;
        }
        self.data.dbg_mh_island_gap.clamp(8, 600)
    }

    /// `GetDebugMhIslandWarnSec`.
    pub fn get_debug_mh_island_warn_sec(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_mh_island_warn_sec.clamp(0, 30)
    }

    /// `GetDebugMhTrapKind`.
    pub fn get_debug_mh_trap_kind(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_mh_trap_kind.clamp(0, 3)
    }

    /// `GetDebugBattleStartMagicKey`.
    pub fn get_debug_battle_start_magic_key(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.debug_battle_start_magic_key
    }

    /// `GetDebugAddHitbackUnits`.
    pub fn get_debug_add_hitback_units(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.debug_add_hitback_units
    }

    /// `GetDebugAddHpUnits`.
    pub fn get_debug_add_hp_units(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.debug_add_hp_units
    }

    /// `GetDebugAddPullUnits`.
    pub fn get_debug_add_pull_units(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.debug_add_pull_units
    }

    /// `GetDebugAddCooltimeUnits`.
    pub fn get_debug_add_cooltime_units(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.debug_add_cooltime_units
    }

    /// `GetDebugAddStuckUnits`.
    pub fn get_debug_add_stuck_units(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.debug_add_stuck_units
    }

    /// `GetDebugAddSeikanUnits`.
    pub fn get_debug_add_seikan_units(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.debug_add_seikan_units
    }

    /// `GetDebugAddHitstopUnits`.
    pub fn get_debug_add_hitstop_units(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.debug_add_hitstop_units
    }

    /// `GetDebugSeikanUnitPct`.
    pub fn get_debug_seikan_unit_pct(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.dbg_seikan_unit_pct
    }

    /// `GetDebugSeikanUnitCap`.
    pub fn get_debug_seikan_unit_cap(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.dbg_seikan_unit_cap
    }

    /// `GetDebugMagiikiSeikanPow`.
    pub fn get_debug_magiiki_seikan_pow(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.dbg_magiiki_seikan_pow
    }

    /// `GetDebugEnemyEvadePermille`.
    pub fn get_debug_enemy_evade_permille(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_enemy_evade_permille
    }

    /// `GetDebugEnemyPassThrough`.
    pub fn get_debug_enemy_pass_through(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_enemy_pass_through
    }

    /// `GetDebugEnemyPassRepulsePermille`.
    pub fn get_debug_enemy_pass_repulse_permille(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_enemy_pass_repulse_permille
    }

    /// `GetDebugDefenseHitback`.
    pub fn get_debug_defense_hitback(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_defense_hitback
    }

    /// `GetDebugEnemyEvadeAccel`.
    pub fn get_debug_enemy_evade_accel(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_enemy_evade_accel
    }

    /// `GetDebugEnemyEvadeAccelPermille`.
    pub fn get_debug_enemy_evade_accel_permille(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_enemy_evade_accel_permille
    }

    /// `GetDebugEnemyEvadeAccelDs`.
    pub fn get_debug_enemy_evade_accel_ds(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_enemy_evade_accel_ds
    }

    /// `GetDebugSeihekiCritPct`.
    pub fn get_debug_seiheki_crit_pct(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.debug_seiheki_crit_pct
    }

    /// `IsDebugFieldVerify`.
    pub fn is_debug_field_verify(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.debug_field_verify
    }

    /// `GetDebugFieldPassage`.
    pub fn get_debug_field_passage(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.debug_field_passage.clamp(0, 400)
    }

    /// `IsFieldZakoClampOwnCircle`.
    pub fn is_field_zako_clamp_own_circle(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.debug_field_zako_clamp == 1
    }

    /// `IsFieldDockEnabled`.
    pub fn is_field_dock_enabled(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.debug_field_dock == 1
    }

    /// `GetDebugFieldGap`.
    pub fn get_debug_field_gap(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.debug_field_dock_gap.clamp(0, 400)
    }

    /// `GetDebugFieldDockSpeed`.
    pub fn get_debug_field_dock_speed(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.debug_field_dock_speed.clamp(0, 200)
    }

    /// `GetSpawnClusterHalfDeg`.
    pub fn get_spawn_cluster_half_deg(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.debug_spawn_cluster_deg.clamp(-1, 180)
    }

    /// `GetSpawnClusterSepDeg`.
    pub fn get_spawn_cluster_sep_deg(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.debug_spawn_cluster_sep.clamp(-1, 180)
    }

    /// `GetZakoDensityArea`.
    pub fn get_zako_density_area(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.debug_zako_density_area.clamp(0, 4000)
    }

    /// `GetSlowCircleLvOverride`.
    pub fn get_slow_circle_lv_override(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.debug_slowcircle_lv.clamp(0, 9)
    }

    /// `GetBossFloorTraps`.
    pub fn get_boss_floor_traps(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_boss_floor_traps.clamp(0, 6)
    }

    /// `GetWavePatternOverride`.
    pub fn get_wave_pattern_override(&self) -> String {
        if !self.harness_active {
            return String::new();
        }
        self.data.debug_wave_pattern.clone()
    }

    /// `GetWallStopDist`.
    pub fn get_wall_stop_dist(&self) -> f32 {
        if !self.harness_active {
            return 0.0;
        }
        self.data.debug_wall_stop_dist.clamp(0, 400) as f32
    }

    /// `GetDebugFieldMainTheme`.
    pub fn get_debug_field_main_theme(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.debug_field_main_theme
    }

    /// `GetDebugFieldSubTheme`.
    pub fn get_debug_field_sub_theme(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.debug_field_sub_theme
    }

    /// `GetDebugFieldCamMultiX100`.
    pub fn get_debug_field_cam_multi_x100(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.debug_field_cam_multi_x100.max(0)
    }

    /// `GetDebugFieldCamSizeMaxX100`.
    pub fn get_debug_field_cam_size_max_x100(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.debug_field_cam_size_max_x100.max(0)
    }

    /// `GetDebugChaosDualCircle`.
    pub fn get_debug_chaos_dual_circle(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.dbg_chaos_dual_circle
    }

    /// `GetDebugPullAnchor`.
    pub fn get_debug_pull_anchor(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.dbg_pull_anchor
    }

    /// `GetDebugThirdCircleDown`.
    pub fn get_debug_third_circle_down(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.dbg_third_circle_down
    }

    /// `GetDebugGoalDirDeg`.
    pub fn get_debug_goal_dir_deg(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.dbg_goal_dir_deg
    }

    /// `GetDebugExtraHandcuffs`.
    pub fn get_debug_extra_handcuffs(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_extra_handcuffs
    }

    /// `GetDebugSubShrinkFast`.
    pub fn get_debug_sub_shrink_fast(&self) -> i32 {
        if !self.harness_active {
            return 1;
        }
        self.data.dbg_sub_shrink_fast.clamp(1, 1000)
    }

    /// `GetDebugZetchoActivate`.
    pub fn get_debug_zetcho_activate(&self) -> String {
        if !self.harness_active {
            return String::new();
        }
        self.data.dbg_zetcho_activate.clone()
    }

    /// `GetDebugStartMagicKey`.
    pub fn get_debug_start_magic_key(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_start_magic_key.max(0)
    }

    /// `GetDebugStrayHandId`.
    pub fn get_debug_stray_hand_id(&self) -> String {
        if !self.harness_active {
            return String::new();
        }
        self.data.dbg_stray_hand_id.clone()
    }

    /// `GetDebugRingsUnsealed`.
    pub fn get_debug_rings_unsealed(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.dbg_rings_unsealed
    }

    /// `GetDebugPullAnchorSpeed`.
    pub fn get_debug_pull_anchor_speed(&self) -> i32 {
        if !self.harness_active {
            return 100;
        }
        self.data.dbg_pull_anchor_speed.clamp(1, 10000)
    }

    /// `GetDebugNoiseStage`.
    pub fn get_debug_noise_stage(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_noise_stage.clamp(0, 4)
    }

    /// `GetDebugEliteHpPercent`.
    pub fn get_debug_elite_hp_percent(&self) -> i32 {
        if !self.harness_active {
            return 100;
        }
        self.data.dbg_elite_hp_percent.clamp(1, 100)
    }

    /// `GetDebugZakoLvCap`.
    pub fn get_debug_zako_lv_cap(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_zako_lv_cap.max(0)
    }

    /// `GetDebugBossHpPercent`.
    pub fn get_debug_boss_hp_percent(&self) -> i32 {
        if !self.harness_active {
            return 100;
        }
        self.data.dbg_boss_hp_percent.clamp(1, 100)
    }

    /// `GetDebugPlayerDamageX`.
    pub fn get_debug_player_damage_x(&self) -> i32 {
        if !self.harness_active {
            return 1;
        }
        self.data.dbg_player_damage_x.clamp(1, 100)
    }

    /// `GetDebugNoiseConeTurnBlend`.
    pub fn get_debug_noise_cone_turn_blend(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_noise_cone_turn_blend.clamp(0, 1000)
    }

    /// `GetDebugNoiseClashDist`.
    pub fn get_debug_noise_clash_dist(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_noise_clash_dist.clamp(0, 4000)
    }

    /// `GetDebugNoiseESplit`.
    pub fn get_debug_noise_e_split(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_noise_e_split.clamp(0, 7)
    }

    /// `GetDebugNoiseESplitTrait`.
    pub fn get_debug_noise_e_split_trait(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_noise_e_split_trait.clamp(0, 5)
    }

    /// `GetDebugNoiseEForceWinSec`.
    pub fn get_debug_noise_e_force_win_sec(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_noise_e_force_win.clamp(0, 3600)
    }

    /// `GetDebugNoiseERescue`.
    pub fn get_debug_noise_e_rescue(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_noise_e_rescue.clamp(0, 41)
    }

    /// `GetDebugBlindWitchShowcase`.
    pub fn get_debug_blind_witch_showcase(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_blind_witch_showcase.clamp(0, 400)
    }

    /// `GetDebugNoiseEGirlPullSpeed`.
    pub fn get_debug_noise_e_girl_pull_speed(&self) -> i32 {
        if !self.harness_active || self.data.dbg_noise_e_girl_pull_speed <= 0 {
            return 100;
        }
        self.data.dbg_noise_e_girl_pull_speed.clamp(1, 100000)
    }

    /// `GetDebugNoiseEGirlPullSpeedRaw`.
    pub fn get_debug_noise_e_girl_pull_speed_raw(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_noise_e_girl_pull_speed.clamp(0, 100000)
    }

    /// `GetDebugNoiseEFuckCancel`.
    pub fn get_debug_noise_e_fuck_cancel(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_noise_e_fuck_cancel.clamp(0, 1000)
    }

    /// `GetDebugNoiseCounterPermille`.
    pub fn get_debug_noise_counter_permille(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_noise_counter_permille.clamp(0, 1000)
    }

    /// `GetDebugNoiseECapture`.
    pub fn get_debug_noise_e_capture(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_noise_e_capture.clamp(0, 41)
    }

    /// `GetDebugNoiseEFuse`.
    pub fn get_debug_noise_e_fuse(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_noise_e_fuse.clamp(0, 1)
    }

    /// `IsDebugNoiseSwarmAuto`.
    pub fn is_debug_noise_swarm_auto(&self) -> bool {
        if !self.input_active {
            return false;
        }
        self.data.dbg_noise_swarm == 1
    }

    /// `GetDebugNoiseSwarmHands`.
    pub fn get_debug_noise_swarm_hands(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_hands.clamp(0, 100)
    }

    /// `GetDebugNoiseSwarmSpawn`.
    pub fn get_debug_noise_swarm_spawn(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_spawn.clamp(0, 64)
    }

    /// `GetDebugNoiseSwarmInterval`.
    pub fn get_debug_noise_swarm_interval(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_interval.clamp(0, 1200)
    }

    /// `GetDebugNoiseSwarmAliveMax`.
    pub fn get_debug_noise_swarm_alive_max(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_alive_max.clamp(0, 240)
    }

    /// `GetDebugNoiseSwarmRadius`.
    pub fn get_debug_noise_swarm_radius(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_radius.clamp(0, 1000)
    }

    /// `GetDebugNoiseSwarmKind`.
    pub fn get_debug_noise_swarm_kind(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_kind.clamp(0, 4)
    }

    /// `GetDebugNoiseSwarmField`.
    pub fn get_debug_noise_swarm_field(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_field.clamp(0, 6000)
    }

    /// `GetDebugNoiseSwarmHandsStep`.
    pub fn get_debug_noise_swarm_hands_step(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_hands_step.clamp(0, 100)
    }

    /// `GetDebugNoiseSwarmKillsPerLv`.
    pub fn get_debug_noise_swarm_kills_per_lv(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_kills_per_lv.clamp(0, 100000)
    }

    /// `GetDebugNoiseSwarmHandsPerLv`.
    pub fn get_debug_noise_swarm_hands_per_lv(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_hands_per_lv.clamp(0, 100)
    }

    /// `GetDebugNoiseSwarmLvCap`.
    pub fn get_debug_noise_swarm_lv_cap(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_lv_cap.clamp(0, 999)
    }

    /// `GetDebugNoiseSwarmLvSec`.
    pub fn get_debug_noise_swarm_lv_sec(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_lv_sec.clamp(0, 36000)
    }

    /// `GetDebugNoiseSwarmMagiStopSec`.
    pub fn get_debug_noise_swarm_magi_stop_sec(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_magi_stop_sec.clamp(0, 600)
    }

    /// `GetDebugNoiseSwarmFuckMult`.
    pub fn get_debug_noise_swarm_fuck_mult(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_fuck_mult.clamp(0, 100)
    }

    /// `GetDebugNoiseSwarmFuckLvStep`.
    pub fn get_debug_noise_swarm_fuck_lv_step(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_fuck_lv_step.clamp(0, 100)
    }

    /// `GetDebugNoiseSwarmBfPush`.
    pub fn get_debug_noise_swarm_bf_push(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_bf_push.clamp(0, 2000)
    }

    /// `GetDebugNoiseSwarmHeavyStartPct`.
    pub fn get_debug_noise_swarm_heavy_start_pct(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_heavy_start_pct.clamp(0, 33)
    }

    /// `GetDebugNoiseSwarmHeavyFullLv`.
    pub fn get_debug_noise_swarm_heavy_full_lv(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_heavy_full_lv.clamp(0, 999)
    }

    /// `GetDebugNoiseSwarmMixT1`.
    pub fn get_debug_noise_swarm_mix_t1(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_mix_t1.clamp(0, 101)
    }

    /// `GetDebugNoiseSwarmMixT2`.
    pub fn get_debug_noise_swarm_mix_t2(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_mix_t2.clamp(0, 101)
    }

    /// `GetDebugNoiseSwarmMixMidBase`.
    pub fn get_debug_noise_swarm_mix_mid_base(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_mix_mid_base.clamp(0, 100)
    }

    /// `GetDebugNoiseSwarmMixMidArrow`.
    pub fn get_debug_noise_swarm_mix_mid_arrow(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_mix_mid_arrow.clamp(0, 100)
    }

    /// `GetDebugNoiseSwarmMixLateBase`.
    pub fn get_debug_noise_swarm_mix_late_base(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_mix_late_base.clamp(0, 100)
    }

    /// `GetDebugNoiseSwarmMixLateArrow`.
    pub fn get_debug_noise_swarm_mix_late_arrow(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_mix_late_arrow.clamp(0, 100)
    }

    /// `GetDebugNoiseSwarmMixLateGuard`.
    pub fn get_debug_noise_swarm_mix_late_guard(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_mix_late_guard.clamp(0, 100)
    }

    /// `GetDebugNoiseSwarmGuardCap`.
    pub fn get_debug_noise_swarm_guard_cap(&self) -> i32 {
        if !self.input_active {
            return 0;
        }
        self.data.dbg_noise_swarm_guard_cap.clamp(0, 100)
    }

    /// `GetDebugMesStopForceOffSec`.
    pub fn get_debug_mes_stop_force_off_sec(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.dbg_mes_stop_force_off_sec.clamp(0, 3600)
    }

    /// `IsAutoWalkHoldThroughMesStop`.
    pub fn is_auto_walk_hold_through_mes_stop(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.dbg_autowalk_hold_through_mes_stop
    }

    /// `GetDeterministicSeed`.
    pub fn get_deterministic_seed(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.deterministic_seed
    }

    /// `GetInputRecord`.
    pub fn get_input_record(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.input_record
    }

    /// `GetInputRecordRun`.
    pub fn get_input_record_run(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.input_record_run
    }

    /// `GetDetRenderFps`.
    pub fn get_det_render_fps(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        self.data.det_render_fps.clamp(0, 480)
    }

    /// `DebugReplayReverseRolls`.
    pub fn debug_replay_reverse_rolls(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.debug_replay_reverse_rolls
    }

    /// `DebugReplayPause`.
    pub fn debug_replay_pause(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.debug_replay_pause
    }

    /// `DebugReplaySeekCancel`.
    pub fn debug_replay_seek_cancel(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.debug_replay_seek_cancel
    }

    /// `DebugReplaySpeed`.
    pub fn debug_replay_speed(&self) -> i32 {
        if !self.harness_active {
            return 1;
        }
        self.data.debug_replay_speed.clamp(1, 64)
    }

    /// `DebugReplayShareExport`.
    pub fn debug_replay_share_export(&self) -> String {
        if !self.harness_active {
            return String::new();
        }
        self.data.debug_replay_share_export.clone()
    }

    /// `DebugReplaySharePlay`.
    pub fn debug_replay_share_play(&self) -> String {
        if !self.harness_active {
            return String::new();
        }
        self.data.debug_replay_share_play.clone()
    }

    /// `DebugReplayShareAllowDevData`.
    pub fn debug_replay_share_allow_dev_data(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.debug_replay_share_allow_dev_data
    }

    /// `DebugReplayMigrate`.
    pub fn debug_replay_migrate(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.debug_replay_migrate
    }

    /// `DebugReplayShareForceDefeatStage`.
    pub fn debug_replay_share_force_defeat_stage(&self) -> String {
        if !self.harness_active {
            return String::new();
        }
        self.data
            .debug_replay_share_force_defeat_stage
            .trim()
            .to_string()
    }

    /// `SaveBackupRootOverride`.
    pub fn save_backup_root_override(&self) -> String {
        if !self.harness_active {
            return String::new();
        }
        self.data.save_backup_root.trim().to_string()
    }

    /// `SaveBackupUseProductRoot`.
    pub fn save_backup_use_product_root(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.save_backup_use_product_root
    }

    /// `ReplayShareEndpointOverride`.
    pub fn replay_share_endpoint_override(&self) -> String {
        if !self.harness_active {
            return String::new();
        }
        self.data.replay_share_endpoint_override.trim().to_string()
    }

    /// `ReportEndpointOverride`.
    pub fn report_endpoint_override(&self) -> String {
        if !self.harness_active {
            return String::new();
        }
        self.data.report_endpoint_override.trim().to_string()
    }

    /// `ReplayShareUploadEnabled`.
    pub fn replay_share_upload_enabled(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.replay_share_upload_enabled
    }

    /// `ReplayShareFeedbackEnabled`.
    pub fn replay_share_feedback_enabled(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.replay_share_feedback_enabled
    }

    /// `ReplayShareBorrowEnabled`.
    pub fn replay_share_borrow_enabled(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.replay_share_borrow_enabled
    }

    /// `DebugLoopCounter`.
    pub fn debug_loop_counter(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.debug_loop_counter
    }

    /// `DebugInmonLv`.
    pub fn debug_inmon_lv(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.dbg_inmon_lv
    }

    /// `DebugGrantSeiheki`.
    pub fn debug_grant_seiheki(&self) -> String {
        if !self.harness_active {
            return String::new();
        }
        self.data.dbg_grant_seiheki.trim().to_string()
    }

    /// `DebugTierCleared`.
    pub fn debug_tier_cleared(&self) -> String {
        if !self.harness_active {
            return String::new();
        }
        self.data.dbg_tier_cleared.trim().to_string()
    }

    /// `DebugZetchoReveal`.
    pub fn debug_zetcho_reveal(&self) -> String {
        if !self.harness_active {
            return String::new();
        }
        self.data.dbg_zetcho_reveal.trim().to_string()
    }

    /// `DebugTierNotified`.
    pub fn debug_tier_notified(&self) -> String {
        if !self.harness_active {
            return String::new();
        }
        self.data.dbg_tier_notified.trim().to_string()
    }

    /// `DebugTierSeedPending`.
    pub fn debug_tier_seed_pending(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.dbg_tier_seed_pending
    }

    /// `DebugTierUncleared`.
    pub fn debug_tier_uncleared(&self) -> String {
        if !self.harness_active {
            return String::new();
        }
        self.data.dbg_tier_uncleared.trim().to_string()
    }

    /// `DebugChaosBossFirst`.
    pub fn debug_chaos_boss_first(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.dbg_chaos_boss_first
    }

    /// `DebugChaosLeapFloor`.
    pub fn debug_chaos_leap_floor(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.dbg_chaos_leap_floor
    }

    /// `DebugTierLastPick`.
    pub fn debug_tier_last_pick(&self) -> String {
        if !self.harness_active {
            return String::new();
        }
        self.data.dbg_tier_last_pick.trim().to_string()
    }

    /// `DebugJailbreakDecl`.
    pub fn debug_jailbreak_decl(&self) -> String {
        if !self.harness_active {
            return String::new();
        }
        self.data.debug_jailbreak_decl.trim().to_string()
    }

    /// `DebugSetDefeatStreak`.
    pub fn debug_set_defeat_streak(&self) -> String {
        if !self.harness_active {
            return String::new();
        }
        self.data.debug_set_defeat_streak.trim().to_string()
    }

    /// `AutoWalkShadowLog`.
    pub fn auto_walk_shadow_log(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.auto_walk_shadow_log
    }

    /// `DebugReplayStop`.
    pub fn debug_replay_stop(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.debug_replay_stop
    }

    /// `GuideEnabled`.
    pub fn guide_enabled(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.guide_enable
    }

    /// `TouchUiForce`.
    pub fn touch_ui_force(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.touch_ui_force
    }

    /// `SurveyEnabled`.
    pub fn survey_enabled(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.survey_enable
    }

    /// `DbgAdvClipShader`.
    pub fn dbg_adv_clip_shader(&self) -> String {
        if !self.harness_active {
            return String::new();
        }
        self.data.dbg_adv_clip_shader.clone()
    }

    /// `DbgAdvClipNugi`.
    pub fn dbg_adv_clip_nugi(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.dbg_adv_clip_nugi
    }

    /// `DbgAdvClipHaitenai`.
    pub fn dbg_adv_clip_haitenai(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        self.data.dbg_adv_clip_haitenai
    }

    /// `IgnoreRealMouse`.
    pub fn ignore_real_mouse(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.ignore_real_mouse
    }

    /// `GetAutoWalkTarget`.
    pub fn get_auto_walk_target(&self) -> String {
        if !self.harness_active {
            return String::new();
        }
        self.data.auto_walk_target.clone()
    }

    /// `GetDebugNoFloorClear`.
    pub fn get_debug_no_floor_clear(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        self.data.dbg_no_floor_clear
    }

    /// `DebugReplayPlay`.
    pub fn debug_replay_play(&self) -> String {
        if !self.harness_active {
            return String::new();
        }
        self.data.debug_replay_play.trim().to_string()
    }

    /// `MhActive()`: the monster-house gate — input present and
    /// active, nothing more.
    pub fn mh_active(&self) -> bool {
        self.input_active
    }

    /// `NoiseSwarmCfgOn()`: the noise-swarm gate, same shape as
    /// `MhActive`.
    pub fn noise_swarm_cfg_on(&self) -> bool {
        self.input_active
    }

    /// `IsSkipBattle(battleKind, stageId)`: a battle-kind skip
    /// flag wins first; otherwise the stage-colour skip flags.
    pub fn is_skip_battle(&self, battle_kind: &str, stage_id: Option<&str>) -> bool {
        if !self.harness_active {
            return false;
        }
        let d = &self.data;
        let kind_flag = match battle_kind {
            "zako" => d.skip_zako,
            "elite" => d.skip_elite,
            "boss_box" => d.skip_boss_box,
            "boss_sphink" => d.skip_boss_sphink,
            "boss_noise" => d.skip_boss_noise,
            _ => false,
        };
        if kind_flag {
            return true;
        }
        match stage_id {
            Some("red") => d.stage_skip_red,
            Some("yellow") => d.stage_skip_yellow,
            Some("mixed") => d.stage_skip_mixed,
            _ => false,
        }
    }

    /// `IsSkipTrap(trapKind)`.
    pub fn is_skip_trap(&self, trap_kind: &str) -> bool {
        if !self.harness_active {
            return false;
        }
        match trap_kind {
            "lever_escape" => self.data.skip_lever_escape,
            "fuck_mode" => self.data.skip_fuck_mode,
            "pinball" => self.data.skip_pinball,
            "pera_pera" => self.data.skip_pera_pera,
            _ => false,
        }
    }

    /// Whether a raw `dbg_loop5_force_end` value names one of the
    /// abolished codes (`A2`/`E`/`B0`) the original warns about
    /// and ignores.
    pub fn dbg_loop5_force_end_is_abolished(raw: &str) -> bool {
        matches!(raw, "A2" | "E" | "B0")
    }

    /// `GetDbgLoop5ForceEnd()`: `"D"` normalises to `"D0"`;
    /// `A`/`B`/`C`/`D0`/`D1` pass through; abolished codes and
    /// anything else read as `""`.
    pub fn get_dbg_loop5_force_end(&self) -> String {
        if !self.harness_active {
            return String::new();
        }
        match self.data.dbg_loop5_force_end.as_str() {
            "D" => String::from("D0"),
            "A" | "B" | "C" | "D0" | "D1" => self.data.dbg_loop5_force_end.clone(),
            _ => String::new(),
        }
    }

    /// `GetSynthUi()`: the configured synth UI, or `"legacy"`
    /// when unset or gated off.
    pub fn get_synth_ui(&self) -> String {
        if self.harness_active && !self.data.synth_ui.is_empty() {
            return self.data.synth_ui.clone();
        }
        String::from("legacy")
    }

    /// `IsAutoWalkToGoal()`: gated off → false; the field set →
    /// true; the field unset → the product drive decides.
    pub fn is_auto_walk_to_goal(&self, product_driving: bool) -> bool {
        if !self.harness_active {
            return false;
        }
        if !self.data.auto_walk_to_goal {
            return product_driving;
        }
        true
    }

    /// `IsAutoWalkOnlyFromPauseMenu()`: not harness-gated — only
    /// meaningful while the product drive is driving.
    pub fn is_auto_walk_only_from_pause_menu(
        &self,
        product_driving: bool,
        config_present: bool,
    ) -> bool {
        if !product_driving {
            return false;
        }
        if config_present {
            return !self.data.auto_walk_to_goal;
        }
        true
    }

    /// `GetGoalRushHpRatio(def)`: the caller's default unless the
    /// stored ratio lies in `[0, 1]`.
    pub fn get_goal_rush_hp_ratio(&self, def: f32) -> f32 {
        if !self.harness_active {
            return def;
        }
        let v = self.data.goal_rush_hp_ratio;
        if !(0.0..=1.0).contains(&v) {
            return def;
        }
        v
    }

    /// `IsDbgShowFieldMarkers()`: shown = requested and not
    /// hidden.
    pub fn is_dbg_show_field_markers(&self) -> bool {
        if !self.harness_active {
            return false;
        }
        if self.data.dbg_show_field_markers {
            return !self.data.dbg_hide_field_markers;
        }
        false
    }

    /// `GetDebugStartAcmeLv()`: −1 unless the stored level is
    /// non-negative, then clamped to `[0, 99]`.
    pub fn get_debug_start_acme_lv(&self) -> i32 {
        if !self.harness_active {
            return -1;
        }
        if self.data.dbg_start_acme_lv >= 0 {
            return self.data.dbg_start_acme_lv.clamp(0, 99);
        }
        -1
    }

    /// `GetDebugFieldLenMax()`: 0 unless the stored max is
    /// positive, then clamped to `[50, 800]`.
    pub fn get_debug_field_len_max(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        let v = self.data.debug_field_len_max;
        if v <= 0 {
            return 0;
        }
        v.clamp(50, 800)
    }

    /// `GetDebugSeihekiCrit()`: the stored kind string parsed by
    /// the host's `Cal.ParseSeihekiCrit` equivalent.
    pub fn get_debug_seiheki_crit(&self, parse: impl Fn(&str) -> i32) -> i32 {
        if !self.harness_active {
            return 0;
        }
        parse(&self.data.debug_seiheki_crit_kind)
    }

    /// `GetDebugStartFloor()`: 0 unless the stored floor is
    /// positive, then clamped to `[1, 14]`.
    pub fn get_debug_start_floor(&self) -> i32 {
        if !self.harness_active {
            return 0;
        }
        if self.data.debug_start_floor <= 0 {
            return 0;
        }
        self.data.debug_start_floor.clamp(1, 14)
    }

    /// `IsSquadEnabled()`: defaults to true when gated off.
    pub fn is_squad_enabled(&self) -> bool {
        if !self.harness_active {
            return true;
        }
        self.data.debug_squad_mode != 0
    }

    /// `IsZakoDensityExpandEnabled()`: defaults to true when
    /// gated off.
    pub fn is_zako_density_expand_enabled(&self) -> bool {
        if !self.harness_active {
            return true;
        }
        self.data.debug_zako_density_expand != 0
    }

    /// `ShouldRecordReplay()`: not harness-gated. A save-side
    /// record-off wins; non-dev builds always record; on dev
    /// builds the config flag decides (defaulting to record when
    /// no config exists).
    pub fn should_record_replay(
        &self,
        save_record_off: bool,
        is_dev_version: bool,
        config_present: bool,
    ) -> bool {
        if save_record_off {
            return false;
        }
        if !is_dev_version {
            return true;
        }
        if config_present {
            return self.data.replay_record;
        }
        true
    }

    /// `ToggleReplayRecord()`: flips the stored flag and returns
    /// the new value. Persisting the config file is the host's
    /// part of the original.
    pub fn toggle_replay_record(&mut self) -> bool {
        self.data.replay_record = !self.data.replay_record;
        self.data.replay_record
    }

    /// `DebugBoxResetStr(name)`: the named string field, trimmed;
    /// unknown names read as `""`.
    pub fn debug_box_reset_str(&self, name: &str) -> String {
        if !self.harness_active {
            return String::new();
        }
        let v = match name {
            "dbg_study_lv" => &self.data.dbg_study_lv,
            "dbg_seiheki_copies" => &self.data.dbg_seiheki_copies,
            "dbg_box_empty" => &self.data.dbg_box_empty,
            "dbg_box_reset_used" => &self.data.dbg_box_reset_used,
            _ => return String::new(),
        };
        v.trim().to_string()
    }

    /// `DebugBoxResetInt(name)`: the named int field; unknown
    /// names read as −1.
    pub fn debug_box_reset_int(&self, name: &str) -> i32 {
        if !self.harness_active {
            return -1;
        }
        match name {
            "dbg_seiheki_slot2_got" => self.data.dbg_seiheki_slot2_got,
            "dbg_magic_key_cap_got" => self.data.dbg_magic_key_cap_got,
            "dbg_ink_bottle_got" => self.data.dbg_ink_bottle_got,
            "dbg_gray_best" => self.data.dbg_gray_best,
            "dbg_facility_bits" => self.data.dbg_facility_bits,
            "dbg_loop5_end_seen" => self.data.dbg_loop5_end_seen,
            "dbg_chaos_sticks" => self.data.dbg_chaos_sticks,
            "dbg_h_tama" => self.data.dbg_h_tama,
            _ => -1,
        }
    }

    /// `DebugForceTier()`: forced to 0 while a replay or a
    /// start-state application is active.
    pub fn debug_force_tier(&self, replay_active: bool) -> i32 {
        if !self.harness_active || replay_active {
            return 0;
        }
        self.data.dbg_force_tier
    }

    /// `SafeInsetPx()`: per-side insets floored at 0.
    pub fn safe_inset_px(&self) -> (f32, f32) {
        if !self.harness_active {
            return (0.0, 0.0);
        }
        (
            self.data.safe_inset_l.max(0) as f32,
            self.data.safe_inset_r.max(0) as f32,
        )
    }

    /// `ScreenSize()`: per-axis override or the 1920×1080
    /// default when the stored value is not positive.
    pub fn screen_size(&self) -> (i32, i32) {
        if !self.harness_active {
            return (0, 0);
        }
        (
            if self.data.screen_w > 0 {
                self.data.screen_w
            } else {
                1920
            },
            if self.data.screen_h > 0 {
                self.data.screen_h
            } else {
                1080
            },
        )
    }

    /// `GetBattleMode()`: `"auto"` and unknown values normalise
    /// to `""` (auto); `collect`/`fight`/`evade`/`goal`/`camp`
    /// pass through. The second return is the unknown value the
    /// host should warn about — `Some` only the first time each
    /// distinct unknown value is seen.
    pub fn get_battle_mode(&mut self) -> (String, Option<String>) {
        if !self.harness_active {
            return (String::new(), None);
        }
        let mode = self.data.battle_mode.clone();
        if mode.is_empty() {
            return (String::new(), None);
        }
        match mode.as_str() {
            "auto" => (String::new(), None),
            "collect" | "fight" | "evade" | "goal" | "camp" => (mode, None),
            _ => {
                let warn = if self.warned_unknown_battle_mode != mode {
                    self.warned_unknown_battle_mode = mode.clone();
                    Some(mode)
                } else {
                    None
                };
                (String::new(), warn)
            }
        }
    }

    /// `GetDbgSummonSkillOverrides()`: the stored override array
    /// itself; `None` when gated off or the array is null/empty.
    pub fn get_dbg_summon_skill_overrides(&self) -> Option<Vec<String>> {
        if !self.harness_active || self.data.dbg_summon_skill_overrides.is_empty() {
            return None;
        }
        Some(self.data.dbg_summon_skill_overrides.clone())
    }

    /// `IsReplayShareDebugBuild()`: the host's dev-version check
    /// on the running build, ungated.
    pub fn is_replay_share_debug_build(is_dev_version: bool) -> bool {
        is_dev_version
    }

    /// `AppendReserveEffective(at)`: the `RESERVE_EFFECTIVE`
    /// event's key/value pairs over the host-supplied reserve
    /// stats `[hitback, hp, pull, stun, speed, cooltime, stuck,
    /// seikan]`; `None` when the UI/Save/Cal singletons are not
    /// all present (the host passes `present`).
    pub fn append_reserve_effective(
        present: bool,
        stats: [i32; 8],
        at: &str,
    ) -> Option<(&'static str, Vec<(&'static str, String)>)> {
        if !present {
            return None;
        }
        let keys = [
            "hitback", "hp", "pull", "stun", "speed", "cooltime", "stuck", "seikan",
        ];
        let mut kvs: Vec<(&'static str, String)> = keys
            .iter()
            .zip(stats.iter())
            .map(|(k, v)| (*k, v.to_string()))
            .collect();
        kvs.push(("at", at.to_string()));
        Some(("RESERVE_EFFECTIVE", kvs))
    }

    /// `ReplayLogicKnobs()`: the comma-joined `key:value` knob
    /// string written into replay headers. Always-on keys come
    /// first; conditional keys appear only when their (gated)
    /// getter is non-default, in the original's order.
    pub fn replay_logic_knobs(&self) -> String {
        fn b(v: bool) -> &'static str {
            if v { "1" } else { "0" }
        }
        let mut s = String::new();
        s.push_str(&format!("start_floor:{}", self.get_debug_start_floor()));
        s.push_str(&format!(",noise_stage:{}", self.get_debug_noise_stage()));
        s.push_str(&format!(
            ",boss_hp_pct:{}",
            self.get_debug_boss_hp_percent()
        ));
        if self.get_debug_elite_hp_percent() < 100 {
            s.push_str(&format!(
                ",elite_hp_pct:{}",
                self.get_debug_elite_hp_percent()
            ));
        }
        if self.get_debug_noise_cone_turn_blend() > 0 {
            s.push_str(&format!(
                ",noise_cone_turn_blend:{}",
                self.get_debug_noise_cone_turn_blend()
            ));
        }
        if self.get_debug_noise_clash_dist() > 0 {
            s.push_str(&format!(
                ",noise_clash_dist:{}",
                self.get_debug_noise_clash_dist()
            ));
        }
        if self.get_debug_noise_e_split() > 0 {
            s.push_str(&format!(
                ",noise_e_split:{}",
                self.get_debug_noise_e_split()
            ));
        }
        if self.get_debug_noise_e_split_trait() > 0 {
            s.push_str(&format!(
                ",noise_e_split_trait:{}",
                self.get_debug_noise_e_split_trait()
            ));
        }
        if self.get_debug_blind_witch_showcase() > 0 {
            s.push_str(&format!(
                ",blind_witch_showcase:{}",
                self.get_debug_blind_witch_showcase()
            ));
        }
        if self.get_debug_noise_e_rescue() > 0 {
            s.push_str(&format!(
                ",noise_e_rescue:{}",
                self.get_debug_noise_e_rescue()
            ));
        }
        if self.get_debug_noise_e_girl_pull_speed_raw() > 0 {
            s.push_str(&format!(
                ",noise_e_girl_pull_speed:{}",
                self.get_debug_noise_e_girl_pull_speed_raw()
            ));
        }
        if self.get_debug_noise_e_fuck_cancel() > 0 {
            s.push_str(&format!(
                ",noise_e_fuck_cancel:{}",
                self.get_debug_noise_e_fuck_cancel()
            ));
        }
        if self.get_debug_noise_counter_permille() > 0 {
            s.push_str(&format!(
                ",noise_counter_permille:{}",
                self.get_debug_noise_counter_permille()
            ));
        }
        if self.get_debug_noise_e_capture() > 0 {
            s.push_str(&format!(
                ",noise_e_capture:{}",
                self.get_debug_noise_e_capture()
            ));
        }
        if self.get_debug_noise_e_fuse() > 0 {
            s.push_str(&format!(",noise_e_fuse:{}", self.get_debug_noise_e_fuse()));
        }
        if self.get_debug_noise_e_force_win_sec() > 0 {
            s.push_str(&format!(
                ",noise_e_force_win:{}",
                self.get_debug_noise_e_force_win_sec()
            ));
        }
        if self.is_debug_noise_swarm_auto() {
            s.push_str(",noise_swarm:1");
        }
        if self.get_debug_noise_swarm_hands() > 0 {
            s.push_str(&format!(
                ",noise_swarm_hands:{}",
                self.get_debug_noise_swarm_hands()
            ));
        }
        if self.get_debug_noise_swarm_spawn() > 0 {
            s.push_str(&format!(
                ",noise_swarm_spawn:{}",
                self.get_debug_noise_swarm_spawn()
            ));
        }
        if self.get_debug_noise_swarm_interval() > 0 {
            s.push_str(&format!(
                ",noise_swarm_interval:{}",
                self.get_debug_noise_swarm_interval()
            ));
        }
        if self.get_debug_noise_swarm_alive_max() > 0 {
            s.push_str(&format!(
                ",noise_swarm_alive_max:{}",
                self.get_debug_noise_swarm_alive_max()
            ));
        }
        if self.get_debug_noise_swarm_radius() > 0 {
            s.push_str(&format!(
                ",noise_swarm_radius:{}",
                self.get_debug_noise_swarm_radius()
            ));
        }
        if self.get_debug_noise_swarm_kind() > 0 {
            s.push_str(&format!(
                ",noise_swarm_kind:{}",
                self.get_debug_noise_swarm_kind()
            ));
        }
        if self.get_debug_noise_swarm_field() > 0 {
            s.push_str(&format!(
                ",noise_swarm_field:{}",
                self.get_debug_noise_swarm_field()
            ));
        }
        if self.get_debug_noise_swarm_hands_step() > 0 {
            s.push_str(&format!(
                ",noise_swarm_hands_step:{}",
                self.get_debug_noise_swarm_hands_step()
            ));
        }
        if self.get_debug_noise_swarm_kills_per_lv() > 0 {
            s.push_str(&format!(
                ",noise_swarm_kills_per_lv:{}",
                self.get_debug_noise_swarm_kills_per_lv()
            ));
        }
        if self.get_debug_noise_swarm_hands_per_lv() > 0 {
            s.push_str(&format!(
                ",noise_swarm_hands_per_lv:{}",
                self.get_debug_noise_swarm_hands_per_lv()
            ));
        }
        if self.get_debug_noise_swarm_lv_cap() > 0 {
            s.push_str(&format!(
                ",noise_swarm_lv_cap:{}",
                self.get_debug_noise_swarm_lv_cap()
            ));
        }
        if self.get_debug_noise_swarm_lv_sec() > 0 {
            s.push_str(&format!(
                ",noise_swarm_lv_sec:{}",
                self.get_debug_noise_swarm_lv_sec()
            ));
        }
        if self.get_debug_noise_swarm_magi_stop_sec() > 0 {
            s.push_str(&format!(
                ",noise_swarm_magi_stop_sec:{}",
                self.get_debug_noise_swarm_magi_stop_sec()
            ));
        }
        if self.get_debug_noise_swarm_fuck_mult() > 0 {
            s.push_str(&format!(
                ",noise_swarm_fuck_mult:{}",
                self.get_debug_noise_swarm_fuck_mult()
            ));
        }
        if self.get_debug_noise_swarm_fuck_lv_step() > 0 {
            s.push_str(&format!(
                ",noise_swarm_fuck_lv_step:{}",
                self.get_debug_noise_swarm_fuck_lv_step()
            ));
        }
        if self.get_debug_noise_swarm_bf_push() > 0 {
            s.push_str(&format!(
                ",noise_swarm_bf_push:{}",
                self.get_debug_noise_swarm_bf_push()
            ));
        }
        if self.get_debug_noise_swarm_heavy_start_pct() > 0 {
            s.push_str(&format!(
                ",noise_swarm_heavy_start_pct:{}",
                self.get_debug_noise_swarm_heavy_start_pct()
            ));
        }
        if self.get_debug_noise_swarm_heavy_full_lv() > 0 {
            s.push_str(&format!(
                ",noise_swarm_heavy_full_lv:{}",
                self.get_debug_noise_swarm_heavy_full_lv()
            ));
        }
        if self.get_debug_noise_swarm_mix_t1() > 0 {
            s.push_str(&format!(
                ",noise_swarm_mix_t1:{}",
                self.get_debug_noise_swarm_mix_t1()
            ));
        }
        if self.get_debug_noise_swarm_mix_t2() > 0 {
            s.push_str(&format!(
                ",noise_swarm_mix_t2:{}",
                self.get_debug_noise_swarm_mix_t2()
            ));
        }
        if self.get_debug_noise_swarm_mix_mid_base() > 0 {
            s.push_str(&format!(
                ",noise_swarm_mix_mid_base:{}",
                self.get_debug_noise_swarm_mix_mid_base()
            ));
        }
        if self.get_debug_noise_swarm_mix_mid_arrow() > 0 {
            s.push_str(&format!(
                ",noise_swarm_mix_mid_arrow:{}",
                self.get_debug_noise_swarm_mix_mid_arrow()
            ));
        }
        if self.get_debug_noise_swarm_mix_late_base() > 0 {
            s.push_str(&format!(
                ",noise_swarm_mix_late_base:{}",
                self.get_debug_noise_swarm_mix_late_base()
            ));
        }
        if self.get_debug_noise_swarm_mix_late_arrow() > 0 {
            s.push_str(&format!(
                ",noise_swarm_mix_late_arrow:{}",
                self.get_debug_noise_swarm_mix_late_arrow()
            ));
        }
        if self.get_debug_noise_swarm_mix_late_guard() > 0 {
            s.push_str(&format!(
                ",noise_swarm_mix_late_guard:{}",
                self.get_debug_noise_swarm_mix_late_guard()
            ));
        }
        if self.get_debug_noise_swarm_guard_cap() > 0 {
            s.push_str(&format!(
                ",noise_swarm_guard_cap:{}",
                self.get_debug_noise_swarm_guard_cap()
            ));
        }
        if self.get_debug_mes_stop_force_off_sec() > 0 {
            s.push_str(&format!(
                ",mes_stop_force_off_sec:{}",
                self.get_debug_mes_stop_force_off_sec()
            ));
        }
        s.push_str(&format!(",inv_hp:{}", b(self.is_invincible_player_hp())));
        s.push_str(&format!(
            ",inv_grab:{}",
            b(self.is_invincible_player_grab())
        ));
        s.push_str(&format!(
            ",speed:{}",
            format_speed_0_3(self.get_game_speed_multiplier())
        ));
        s.push_str(",skip:");
        if self.harness_active {
            let d = &self.data;
            for flag in [
                d.skip_zako,
                d.skip_elite,
                d.skip_boss_box,
                d.skip_boss_sphink,
                d.skip_boss_noise,
                d.skip_lever_escape,
                d.skip_fuck_mode,
                d.skip_pinball,
                d.skip_pera_pera,
                d.stage_skip_red,
                d.stage_skip_yellow,
                d.stage_skip_mixed,
            ] {
                s.push_str(b(flag));
            }
        } else {
            s.push('-');
        }
        s.push_str(&format!(
            ",field_verify:{}",
            b(self.is_debug_field_verify())
        ));
        s.push_str(&format!(
            ",theme:{}/{}",
            self.get_debug_field_main_theme(),
            self.get_debug_field_sub_theme()
        ));
        s.push_str(&format!(",dual:{}", b(self.get_debug_chaos_dual_circle())));
        s.push_str(&format!(",cuffs:{}", self.get_debug_extra_handcuffs()));
        if self.get_debug_sub_shrink_fast() > 1 {
            s.push_str(&format!(",sub_shrink:{}", self.get_debug_sub_shrink_fast()));
        }
        s.push_str(&format!(",stray:{}", self.get_debug_stray_hand_id()));
        s.push_str(&format!(",start_key:{}", self.get_debug_start_magic_key()));
        s.push_str(&format!(",rings:{}", b(self.get_debug_rings_unsealed())));
        s.push_str(&format!(",no_clear:{}", b(self.get_debug_no_floor_clear())));
        s.push_str(&format!(",slow_lv:{}", self.get_slow_circle_lv_override()));
        s.push_str(&format!(",wave:{}", self.get_wave_pattern_override()));
        let zetcho = self.get_debug_zetcho_activate();
        if !zetcho.is_empty() {
            s.push_str(&format!(",zetcho:{}", zetcho.replace(',', "/")));
        }
        s
    }
}

/// The `"0.###"` invariant format `ReplayLogicKnobs` uses for
/// the game-speed multiplier: at most three decimals, trailing
/// zeros trimmed.
fn format_speed_0_3(v: f32) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" {
        "0".to_string()
    } else if let Some(rest) = s.strip_prefix("-.") {
        format!("-0.{rest}")
    } else if let Some(rest) = s.strip_prefix('.') {
        format!("0.{rest}")
    } else {
        s.to_string()
    }
}
