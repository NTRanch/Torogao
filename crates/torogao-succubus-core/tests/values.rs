//! Recovered-value layer tests (Leg C). Validation half pins
//! the recovered rows of record; the adversarial half pins the
//! misreadings the recovery rules out.

use torogao_succubus_core::values::*;
use torogao_succubus_core::{Achievement, GameState};

// ---------- validation ----------

#[test]
fn achievement_rows_match_the_34_entry_table() {
    assert_eq!(ACHIEVEMENT_ROW_COUNT, 34);
    assert_eq!(Achievement::count(), 34);
    // Cross-check of record: skin 0's recovered achievement
    // condition is ordinal 29, which in the enum order of
    // record is the total-count-20 achievement.
    assert_eq!(achievement_ordinal(Achievement::SexExtractCount20), 29);
    assert_eq!(skin_achievement_condition(0), Some(29));
}

#[test]
fn skin_rows_are_the_recovered_nine() {
    assert_eq!(SKIN_ROWS.len(), 9);
    // Exactly one default-unlocked skin: id 1 (Delilah).
    let defaults: Vec<u32> = SKIN_ROWS
        .iter()
        .filter(|r| r.unlocked_by_default)
        .map(|r| r.id)
        .collect();
    assert_eq!(defaults, vec![1]);
    assert!(skin_unlocked_by_default(1));
    assert!(!skin_unlocked_by_default(0));
    // Recovered owned-app conditions: skins 2 and 6 only.
    assert_eq!(skin_owned_app_id_condition(2), Some(2455140));
    assert_eq!(skin_owned_app_id_condition(6), Some(3576350));
    assert_eq!(skin_owned_app_id_condition(1), None);
    // Condition evaluation honours each recovered route.
    assert!(skin_conditions_met(1, &[], &[]));
    assert!(skin_conditions_met(0, &[29], &[]));
    assert!(!skin_conditions_met(0, &[28], &[]));
    assert!(skin_conditions_met(2, &[], &[2455140]));
    assert!(!skin_conditions_met(2, &[], &[2455141]));
    // Skins 3,4,5,7,8 carry no recovered condition at all:
    // they are not unlocked by condition evaluation.
    for id in [3, 4, 5, 7, 8] {
        assert!(!skin_conditions_met(id, &[29], &[2455140, 3576350]));
    }
}

#[test]
fn r18_buckets_are_the_recovered_six() {
    let counts: Vec<(&str, usize)> = R18_BUCKETS
        .iter()
        .map(|(loc, kws)| (*loc, kws.len()))
        .collect();
    assert_eq!(
        counts,
        vec![
            ("zh-TW", 50),
            ("zh", 49),
            ("ja", 78),
            ("en", 32),
            ("ko", 19),
            ("ru", 14),
        ]
    );
    assert_eq!(R18_MASK_CHAR, '\u{25cf}');
}

#[test]
fn r18_filter_applies_recovered_buckets_per_locale() {
    let filter = recovered_r18_filter(true);
    // 'en' bucket keyword of record, masked at keyword length.
    assert_eq!(filter.apply("a horny line", "en"), "a ●●●●● line");
    // A locale with no bucket fails open, as measured.
    assert_eq!(filter.apply("a horny line", "de"), "a horny line");
    // Switch off returns text unchanged even with a bucket.
    let off = recovered_r18_filter(false);
    assert_eq!(off.apply("a horny line", "en"), "a horny line");
    // ja bucket applies to ja text only.
    let ja = filter.apply("精液", "ja");
    assert_eq!(ja, "●●");
    assert_eq!(filter.apply("精液", "en"), "精液");
}

#[test]
fn dialog_wiring_matches_the_recovered_summary() {
    assert_eq!(DIALOG_WIRING.len(), 60);
    assert_eq!(dialog_total_lines(), 575);
    assert_eq!(dialog_cg_groups(), 5);
    assert_eq!(dialog_wiring_integrity(), Ok(()));
    // Group 0 is the Null group: zero lines, of record.
    assert!(DIALOG_WIRING[0].lines.is_empty());
    // The largest group is title 13 with 57 lines, of record.
    let biggest = DIALOG_WIRING.iter().max_by_key(|g| g.lines.len()).unwrap();
    assert_eq!(biggest.title_type, 13);
    assert_eq!(biggest.lines.len(), 57);
    assert!(!NAME_DATA_TYPES.is_empty());
}

#[test]
fn fsm_tuning_counts_and_common_row_are_recovered() {
    // R1 population completion (2026-12-21): these counts are
    // the completed population — 5,014 tuning entries over all
    // 17,433 recovered FSM payloads, 1,288 STATS rows in 74
    // distinct rows — superseding the partial layer's
    // 1,301 / 333 / 38. The common-row assertions below stand
    // unchanged: over playable rows, the completed population's
    // most common row is the same recovered common-enemy
    // tuning (see common_stats_row).
    assert_eq!(FSM_TUNING_COUNT, 5014);
    assert_eq!(FSM_STATS_COUNT, 1288);
    let rows = stats_rows();
    assert_eq!(rows.len(), 74);
    let total: u32 = rows.iter().map(|r| r.count).sum();
    assert_eq!(total, 1288);
    let common = common_stats_row();
    assert_eq!(common.max_hp, 24);
    assert_eq!(common.atk, 4);
    assert!((common.walk_speed - 2.4).abs() < 0.001);
    assert!((common.atk_move_speed - 8.0).abs() < 0.001);
}

#[test]
fn achievement_grants_use_real_setting_rows_end_to_end() {
    // Grant the achievement skin 0 is conditioned on (ordinal
    // 29 = SexExtractCount20) through the mechanism layer, then
    // evaluate the recovered skin row against it.
    let mut st = GameState::new();
    for _ in 0..20 {
        st.record_extract(torogao_succubus_core::EnemyClass::Rookie);
    }
    assert!(st.achievements.contains(&"SexExtractCount20".to_string()));
    let granted: Vec<u32> = st
        .achievements
        .iter()
        .filter_map(|name| {
            Achievement::all()
                .iter()
                .find(|a| format!("{:?}", a) == *name)
                .map(|a| achievement_ordinal(*a))
        })
        .collect();
    assert!(skin_conditions_met(0, &granted, &[]));
}

// ---------- adversarial ----------

#[test]
fn adversarial_uniform_threshold_misreading_still_fails() {
    // The planted-error control from the prior build, restated
    // against the recovered layer: thresholds are NOT uniform.
    let mut st = GameState::new();
    for _ in 0..16 {
        st.record_extract(torogao_succubus_core::EnemyClass::Soldier);
    }
    assert!(!st.achievements.contains(&"SexExtractSoldier".to_string()));
    // 16 extracts do cross the total-20 milestone? No: total is
    // 16, so the count milestones must NOT have fired either.
    assert!(!st.achievements.contains(&"SexExtractCount20".to_string()));
}

#[test]
fn adversarial_unknown_skin_row_is_not_unlocked() {
    assert!(skin_row(99).is_none());
    assert!(!skin_conditions_met(99, &[29], &[2455140]));
    assert!(!skin_unlocked_by_default(99));
}

#[test]
fn adversarial_r18_keyword_from_wrong_locale_does_not_mask() {
    let filter = recovered_r18_filter(true);
    // 'horny' is an en-bucket keyword; the ko bucket must not
    // mask it (buckets are per-locale, as recovered).
    assert_eq!(filter.apply("horny", "ko"), "horny");
}
