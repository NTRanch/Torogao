//! Recovered-value layer (Leg A recovery, Leg C build).
//!
//! Everything in this module is either (a) a recovered value of
//! record — carried in `values_data.rs`, generated mechanically
//! from the extraction seat's proof-retained JSON
//! (`recovered/setting-values.json` sha256 `d85ff1c3…`,
//! `recovered/fsm-tuning.json` sha256 `c4532ce2…`) — or (b) an
//! estate design value, named `ESTATE_*` in the name itself so
//! it can never be misread as the original's number.
//!
//! Coverage honesty: the FSM tuning covers 1,301 of 17,433
//! PlayMakerFSM payloads. The remaining 12,841 are residual R1
//! (fathom value-retention cap); no value in this module is
//! extrapolated from the covered set to the tail.

use crate::{Achievement, R18Filter};

#[path = "values_data.rs"]
mod values_data;
pub use values_data::{
    DIALOG_WIRING, FSM_STATS_COUNT, FSM_TUNING_COUNT, GroupWire, LineWire, NAME_DATA_TYPES,
    R18_BUCKETS, R18_MASK_CHAR, SKIN_ROWS, STATS_ROWS, SkinRow,
};

/// Recovered AchievementSetting row count: 34 rows, type
/// ordinals 0..=33, matching the 34-entry ACHIEVEMENT_TYPE
/// table in the mechanism layer.
pub const ACHIEVEMENT_ROW_COUNT: usize = 34;

/// The recovered R18 filter, ready to apply: switch state is
/// the caller's, buckets are the recovered per-locale keyword
/// lists, and each keyword occurrence is masked with the
/// recovered mask character (U+25CF) repeated to the keyword's
/// char length — the estate reading of the recovered
/// `maskCharacter` + keyword-list shape, named as such.
pub fn recovered_r18_filter(switch_on: bool) -> R18Filter {
    let mut filter = R18Filter::new(switch_on);
    for (locale, keywords) in R18_BUCKETS {
        let pairs: Vec<(String, String)> = keywords
            .iter()
            .map(|kw| {
                (
                    (*kw).to_string(),
                    R18_MASK_CHAR.to_string().repeat(kw.chars().count()),
                )
            })
            .collect();
        filter.add_bucket(locale, pairs);
    }
    filter
}

/// Recovered WeaponSkinSetting row for a WEAPON_SKIN_ID index
/// (0..=8), if present in the recovered rows.
pub fn skin_row(id: u32) -> Option<&'static SkinRow> {
    SKIN_ROWS.iter().find(|r| r.id == id)
}

/// Whether the recovered row says this skin is unlocked by
/// default (exactly one of the 9 rows: id 1, the Delilah skin).
pub fn skin_unlocked_by_default(id: u32) -> bool {
    skin_row(id).is_some_and(|r| r.unlocked_by_default)
}

/// The achievement a recovered skin row is conditioned on, as
/// an ACHIEVEMENT_TYPE ordinal (skin 0 is conditioned on
/// ordinal 29), when the row carries an achievement condition.
pub fn skin_achievement_condition(id: u32) -> Option<u32> {
    skin_row(id).and_then(|r| {
        if r.has_achievement_condition {
            Some(r.achievement_condition)
        } else {
            None
        }
    })
}

/// The Steam app id a recovered skin row is conditioned on
/// (skins 2 and 6 carry one), when present.
pub fn skin_owned_app_id_condition(id: u32) -> Option<u32> {
    skin_row(id).and_then(|r| {
        if r.has_owned_app_id_condition {
            Some(r.owned_app_id_condition)
        } else {
            None
        }
    })
}

/// Evaluate a skin's recovered unlock conditions against the
/// granted achievement ordinals and owned app ids. A row with
/// no conditions and no default unlock is NOT unlocked by this
/// evaluation (its unlock path — story/DLC registry — lives in
/// the mechanism layer, as in the original's split).
pub fn skin_conditions_met(id: u32, granted_ordinals: &[u32], owned_app_ids: &[u32]) -> bool {
    let Some(row) = skin_row(id) else {
        return false;
    };
    if row.unlocked_by_default {
        return true;
    }
    if row.has_achievement_condition && granted_ordinals.contains(&row.achievement_condition) {
        return true;
    }
    if row.has_owned_app_id_condition && owned_app_ids.contains(&row.owned_app_id_condition) {
        return true;
    }
    false
}

/// Map an `Achievement` to its ACHIEVEMENT_TYPE ordinal. The
/// mechanism layer's enum order is the enum order of record
/// (RECORD #250 §3), and the recovered rows are keyed by the
/// same ordinals (skin 0's condition, ordinal 29, is the
/// SexExtractCount20 entry in that order — see the values
/// tests, which pin the cross-check).
pub fn achievement_ordinal(a: Achievement) -> u32 {
    Achievement::all()
        .iter()
        .position(|x| *x == a)
        .expect("achievement is in the table of record") as u32
}

/// Total wired dialogue lines across all recovered groups.
pub fn dialog_total_lines() -> usize {
    DIALOG_WIRING.iter().map(|g| g.lines.len()).sum()
}

/// Recovered dialogue groups that are CG-typed (nonzero
/// CGType): 5 of the 60 groups.
pub fn dialog_cg_groups() -> usize {
    DIALOG_WIRING.iter().filter(|g| g.cg_type != 0).count()
}

/// Integrity check over the full recovered wiring: every
/// group's line count matches the Leg A wiring summary of
/// record (60 groups, 575 lines, 59 non-empty), every shown
/// speaker ordinal is a nameDatas character type or a generic
/// slot value the recovery carries, and every emote ordinal is
/// inside the 13-state CHARACTER_ACTION_TYPE table.
pub fn dialog_wiring_integrity() -> Result<(), &'static str> {
    if DIALOG_WIRING.len() != 60 {
        return Err("group count is not the recovered 60");
    }
    if dialog_total_lines() != 575 {
        return Err("line count is not the recovered 575");
    }
    if DIALOG_WIRING.iter().filter(|g| !g.lines.is_empty()).count() != 59 {
        return Err("non-empty group count is not the recovered 59");
    }
    for g in DIALOG_WIRING {
        for line in g.lines {
            if !(0..13).contains(&line.emote0) {
                return Err("emote ordinal outside the 13-state table");
            }
            for (i, shown) in line.shown.iter().enumerate() {
                let sp = line.speakers[i];
                if *shown && !(-1..21).contains(&sp) {
                    return Err("speaker ordinal outside the recovered range");
                }
            }
        }
    }
    Ok(())
}

/// One decoded recovered STATS tuning row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StatsRow {
    /// How many recovered STATS FSMs carry exactly this row.
    pub count: u32,
    pub max_hp: i64,
    pub atk: i64,
    /// -1 where the FSM carries no EXP variable.
    pub exp: i64,
    pub walk_speed: f32,
    pub atk_move_speed: f32,
}

/// All distinct recovered STATS rows (74), most frequent first.
pub fn stats_rows() -> Vec<StatsRow> {
    STATS_ROWS
        .iter()
        .map(|(count, max_hp, atk, exp, ws_bits, ams_bits)| StatsRow {
            count: *count,
            max_hp: *max_hp,
            atk: *atk,
            exp: *exp,
            walk_speed: f32::from_bits(*ws_bits),
            atk_move_speed: f32::from_bits(*ams_bits),
        })
        .collect()
}

/// The most common recovered STATS row among the rows usable
/// for playable spawns — positive HP, and ATK below the
/// recovered 9999 sentinel, the same criterion `game.rs`
/// applies to every other class pick. The tuning the largest
/// single population of playable recovered STATS FSMs carries
/// (MAXHP 24 / ATK 4 / WalkSpeed 2.4 / ATKMoveSpeed 8.0 in the
/// recovery of record). Used by the player as the common-enemy
/// tuning, cited as recovered, not extrapolated.
///
/// The playable-rows restriction dates from the R1 population
/// completion (2026-12-21, Pax ruling): completing the FSM
/// population (333 -> 1,288 STATS rows) added partial sub-FSM
/// rows — ATK-only rows with HP unset — whose modal row is
/// not an enemy tuning. Over the completed population the
/// unrestricted most-common row is one of those partial rows;
/// over playable rows the pick is the row it always was.
pub fn common_stats_row() -> StatsRow {
    stats_rows()
        .into_iter()
        .filter(|r| r.max_hp > 0 && r.atk >= 0 && r.atk < 9999)
        .max_by_key(|r| r.count)
        .expect("the recovery carries playable STATS rows")
}

// ---------------------------------------------------------------------------
// Recovered player sheet (parity cure C1, 2026-12-24). Mined
// from the R1 PlayMaker FSM layer (17,433 payloads) — the
// player-damage values the earlier acts could not reach. Full
// evidence: the parity lane's MINING-C1 report (seat
// mining-c1/, c1-values.json). Delilah base values are the
// `StatsReset` FSM literals (level2#66766); the globals asset
// stores the Salome preset and is NOT used for Delilah.
// ---------------------------------------------------------------------------

/// RECOVERED: Delilah base MaxHP (StatsReset literal).
pub const PLAYER_BASE_MAX_HP: u32 = 60;
/// RECOVERED: Delilah base ATK (StatsReset literal).
pub const PLAYER_BASE_ATK: u32 = 2;
/// RECOVERED: MaxHP growth per Heart Crystal (Healthy FSM:
/// ItemAmount[0] × 20).
pub const HEART_CRYSTAL_HP: u32 = 20;
/// RECOVERED: EXP per EXP level (Healthy FSM: NowEXP / 1200).
pub const EXP_PER_LEVEL: u32 = 1200;
/// RECOVERED: MaxHP growth per EXP level (Healthy FSM × 30).
pub const EXP_LEVEL_HP: u32 = 30;
/// RECOVERED: player walk speed, world units/second
/// (global Delilah_Speed_Move).
pub const PLAYER_WALK_SPEED: f32 = 7.2;
/// RECOVERED: dash speed, world units/second
/// (Delilah_Speed_Dash, Delilah base).
pub const PLAYER_DASH_SPEED: f32 = 20.0;
/// RECOVERED: dash duration, seconds (Delilah_Time_Dash).
pub const PLAYER_DASH_TIME: f32 = 0.32;
/// RECOVERED: SP cost of a dash (DelSP_Dash base).
pub const PLAYER_DASH_SP: u32 = 60;
/// RECOVERED: jump force, world units/second
/// (Delilah_JumpForce).
pub const PLAYER_JUMP_FORCE: f32 = 21.0;
/// RECOVERED: MaxSP base (StatsReset).
pub const PLAYER_MAX_SP: u32 = 100;
/// RECOVERED: SP regen — +1 per Time_ReSP tick (SP Control
/// FSM; the Salome snapshot carries 0.06 s).
pub const PLAYER_SP_TICK_SECONDS: f32 = 0.06;
/// RECOVERED: MaxMP base (StatsReset). The pod cure costs
/// 1 MP per use (Cure FSM); MP is refilled at Photo Spots.
pub const PLAYER_BASE_MAX_MP: u32 = 1;
/// RECOVERED: pod-heal strength — heal = MaxHP × Cure% / 100
/// (companion-pod Main FSM); Cure% base 40 (StatsReset).
pub const PLAYER_CURE_PERCENT: u32 = 40;
/// RECOVERED: invincibility window after a hit, seconds
/// (Delilah_Time_Invincible; the HitPlayer re-application
/// cadence is the same 1.2 s).
pub const PLAYER_INVINCIBLE_SECONDS: f32 = 1.2;
/// RECOVERED: hit-stun duration, seconds
/// (Delilah_Time_HitStunned).
pub const PLAYER_HIT_STUN_SECONDS: f32 = 0.48;
/// RECOVERED: knockback velocity on a hit, world units/second
/// (Delilah_MoveDamage 4.8, away from the attacker).
pub const PLAYER_KNOCKBACK: f32 = 4.8;
/// RECOVERED: knockdown (HitDown) knockback multipliers over
/// Delilah_MoveDamage (Damage FSM, C1 mining §1.3): x2.4 when
/// the attacker is to either side (AtLift/AtRight branches),
/// x1.8 at zero offset (AtZero branch). The knockdown
/// velocity is sustained — the FSM sets the velocity once and
/// the state waits — not an impulse.
pub const PLAYER_KNOCKDOWN_MULT_SIDE: f32 = 2.4;
/// RECOVERED: knockdown multiplier at zero attacker offset
/// (Damage FSM HitDown, AtZero branch).
pub const PLAYER_KNOCKDOWN_MULT_ZERO: f32 = 1.8;
/// RECOVERED: knockdown rise duration, seconds (Damage FSM
/// HitDown: Wait 0.3 s at the knockback velocity, then
/// Falling to the HitGround wait).
pub const PLAYER_KNOCKDOWN_RISE_SECONDS: f32 = 0.3;
/// RECOVERED: knockdown vertical velocity, world
/// units/second (Damage FSM HitDown sets velocity y = 0.6).
pub const PLAYER_KNOCKDOWN_LIFT: f32 = 0.6;
/// RECOVERED: knockdown ground wait, seconds (Damage FSM
/// HitDown path: 4.0 s on the ground, then 0.5 s get-up).
pub const PLAYER_KNOCKDOWN_SECONDS: f32 = 4.0;
/// RECOVERED: ATK_FuckMultiply reset-path literal (25; the
/// Attack FSM chain renders a base of 23 — the discrepancy is
/// the mining report's §3.2 note; the reset literal governs a
/// fresh run). Charm gain per hit in the build is
/// StatsATK × this / PLAYER_BASE_ATK-scaled — see game.rs.
pub const PLAYER_FUCK_MULTIPLY: u32 = 25;
/// RECOVERED: ATK_ImpactMultiply base (StatsReset).
pub const PLAYER_IMPACT_MULTIPLY: u32 = 4;
/// RECOVERED: CP gain factor on damage taken — CP +=
/// (damage / MaxHP) × StatsCPBuff (HitPlayer FSM; base 2.0).
pub const PLAYER_CP_BUFF: f32 = 2.0;
/// RECOVERED: pod hitbox multipliers over StatsATK (pod STATS
/// FSM census; locator-adjacency attribution — the mining
/// report's §4.3 caveat rides with these numbers).
pub const POD_SHOT_MULT: u32 = 5;
/// RECOVERED: Fan pod multiplier (adjacency attribution).
pub const POD_FAN_MULT: u32 = 6;
/// RECOVERED: Sword pod multiplier (adjacency attribution).
pub const POD_SWORD_MULT: u32 = 6;
/// RECOVERED: weapon fire intervals in attack-stun units
/// (Time_ATKStunned 0.14 s): Shot ×1, Fan ×4, Sword ×2.
pub const WEAPON_INTERVAL_SECONDS: [f32; 3] = [0.14, 0.56, 0.28];
/// RECOVERED: bullet speed, world units/second
/// (Delilah_Weapon_BulletSpeed).
pub const WEAPON_BULLET_SPEED: f32 = 18.0;
/// RECOVERED: enemy HP scale source — HPControl loads
/// HP = STATS MAXHP × DifficultyHPScale; the Normal-mode
/// scale is 1.0 (the buffs' base).
pub const DIFFICULTY_HP_SCALE_NORMAL: f32 = 1.0;

// ---------------------------------------------------------------------------
// Estate design values. The recovery did NOT reach these numbers
// (they live in the R1 FSM tail or in runtime-only state). They
// are the estate's own design choices for the playable build,
// named ESTATE_* so no reader can mistake them for recovered
// values of the original.
// ---------------------------------------------------------------------------

/// ESTATE: player walk speed, world units/second.
/// SUPERSEDED for the stage loop by the recovered
/// PLAYER_WALK_SPEED (parity cure C1, 2026-12-24); kept for
/// the core demo binary, which predates the cure.
pub const ESTATE_PLAYER_WALK_SPEED: f32 = 3.2;
/// ESTATE: player dash speed multiplier over walk speed.
pub const ESTATE_PLAYER_DASH_MULT: f32 = 2.6;
/// ESTATE: player jump initial velocity, world units/second.
pub const ESTATE_PLAYER_JUMP_VELOCITY: f32 = 8.5;
/// ESTATE: gravity, world units/second^2 (no recovered gravity
/// constant exists in the FSM layer; the stage's is estate).
pub const ESTATE_GRAVITY: f32 = -22.0;
/// ESTATE: player max HP for the playable build's stage loop.
/// SUPERSEDED by the recovered sheet (PLAYER_BASE_MAX_HP +
/// growth) in the parity build; kept for the core demo.
pub const ESTATE_PLAYER_MAX_HP: u32 = 100;
/// ESTATE: Shot pod damage per hit. SUPERSEDED by the
/// recovered formula StatsATK × POD_SHOT_MULT (C1).
pub const ESTATE_SHOT_DAMAGE: u32 = 6;
/// ESTATE: Sword damage per hit. SUPERSEDED by StatsATK ×
/// POD_SWORD_MULT (C1).
pub const ESTATE_SWORD_DAMAGE: u32 = 10;
/// ESTATE: Fan pod damage per hit (fan hits in a 3-hit chain).
/// SUPERSEDED by StatsATK × POD_FAN_MULT (C1).
pub const ESTATE_FAN_DAMAGE: u32 = 4;
/// ESTATE: charm applied per landed hit, of 100 to full charm.
pub const ESTATE_CHARM_PER_HIT: u32 = 25;
