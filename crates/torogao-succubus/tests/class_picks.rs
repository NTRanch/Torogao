//! Class-pick stability across values-layer refreshes
//! (2026-12-21, R1 landing): every enemy class's tuning row
//! must equal the pick recorded under the partial (1,301-entry)
//! layer, so completing the recovered population cannot
//! silently retune spawns. The baseline below was captured
//! firsthand from the pre-refresh tree. `count` is not
//! asserted: the completed population legitimately raises the
//! common row's count (97 -> 238) without moving its tuning.

use torogao_succubus::game::class_row;
use torogao_succubus_core::EnemyClass;

fn assert_pick(class: EnemyClass, max_hp: i64, atk: i64, exp: i64, walk: f32, atk_move: f32) {
    let r = class_row(class);
    assert_eq!(r.max_hp, max_hp, "{class:?} max_hp");
    assert_eq!(r.atk, atk, "{class:?} atk");
    assert_eq!(r.exp, exp, "{class:?} exp");
    assert!(
        (r.walk_speed - walk).abs() < 0.001,
        "{class:?} walk_speed {}",
        r.walk_speed
    );
    assert!(
        (r.atk_move_speed - atk_move).abs() < 0.001,
        "{class:?} atk_move_speed {}",
        r.atk_move_speed
    );
}

#[test]
fn class_picks_match_pre_refresh_values() {
    assert_pick(EnemyClass::Soldier, 24, 4, -1, 2.4, 8.0);
    assert_pick(EnemyClass::Rookie, 24, 4, -1, 2.4, 8.0);
    assert_pick(EnemyClass::Orc, 160, 60, 16, 15.0, 4.0);
    assert_pick(EnemyClass::Elf, 24, 4, -1, 2.4, 8.0);
    assert_pick(EnemyClass::Elite, 4800, 52, 20, 8.4, 17.2);
    assert_pick(EnemyClass::Demon, 160, 60, 16, 15.0, 4.0);
}
