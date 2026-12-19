//! Time-loop machine (census R1).
//!
//! Behaviour characterised by the code census (§4), rebuilt as
//! an explicitly owned state machine — no singleton web (X4),
//! and edition gating as DATA predicates, never the
//! version-string suffix test (X3):
//!
//! - `loop_counter` is the 0-based cycle; `loop_day` runs 0..=6;
//!   `loop_time` is the time-of-day slice: a day ends at 10, and
//!   slice 11 is the special chaos time.
//! - Day end banks rewards scaled by `loop_counter` (table in
//!   [`day_end_rewards`]) on days 0/2/4, and may arm a dream
//!   event — days 0/2/4, with 2/4 paid-only.
//! - Dream events are indexed `clamp(loop, 0, 4) * 3 + dayIndex`
//!   for dayIndex 1..=3: 15 in total.
//! - The day-6 leap: at day 6 with time exhausted, a loop-0 or
//!   free-edition player is forced into the noise-defeat battle,
//!   otherwise into the last dungeon; resolution runs the leap
//!   ([`LoopMachine::time_leap`]), which resets per-cycle state
//!   while career totals, unlocks, and story flags persist.
//! - The leap increments `loop_counter` only under the
//!   chaos-shuffle gate: shuffle disabled, OR (loop 0 or the
//!   chaos-noise boss won) AND the chaos stage for the current
//!   loop is shipped. The dream events for the ending loop are
//!   unlocked in the same act, under the same gate.

use crate::rng::GameRng;

/// The edition of the build, as a data value. In the source this
/// distinction exists only behind a string-suffix test (X3,
/// rejected); here it is an explicit input to the gate table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Edition {
    Free,
    Paid,
}

/// One gating predicate, as data (census A7/R1): every condition
/// that is present must hold. This shape — not a string test —
/// is how free-vs-paid and loop-threshold gates are expressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GateRule {
    pub name: &'static str,
    pub edition: Option<Edition>,
    pub min_loop: Option<u32>,
    pub loop_day: Option<u8>,
}

impl GateRule {
    /// Evaluate this rule against the machine's edition and loop state.
    pub fn is_open(&self, edition: Edition, loop_counter: u32, loop_day: u8) -> bool {
        self.edition.is_none_or(|e| e == edition)
            && self.min_loop.is_none_or(|m| loop_counter >= m)
            && self.loop_day.is_none_or(|d| d == loop_day)
    }
}

/// The standard gate table: the census predicate shapes, as data.
///
/// - Dream events on day 0 are edition-free; on days 2 and 4
///   they are paid-only (census §4 / day-end sequence).
/// - Feature/story unlocks keyed to `loop_counter` thresholds
///   (the census `loop_counter >= threshold` family, e.g. the
///   story/ADV unlocks and the loop-2 / loop-3 feature gates)
///   are `min_loop` rules.
/// - The free edition's progression past the first cycle is
///   exercised through the day-6 forced-defeat path, not a cap
///   in the leap; `paid_progression` names the paid side of it.
pub fn standard_gate_table() -> [GateRule; 6] {
    [
        GateRule {
            name: "dream_event_day0",
            edition: None,
            min_loop: None,
            loop_day: Some(0),
        },
        GateRule {
            name: "dream_event_day2",
            edition: Some(Edition::Paid),
            min_loop: None,
            loop_day: Some(2),
        },
        GateRule {
            name: "dream_event_day4",
            edition: Some(Edition::Paid),
            min_loop: None,
            loop_day: Some(4),
        },
        GateRule {
            name: "loop2_feature_gate",
            edition: None,
            min_loop: Some(2),
            loop_day: None,
        },
        GateRule {
            name: "loop3_feature_gate",
            edition: None,
            min_loop: Some(3),
            loop_day: None,
        },
        GateRule {
            name: "paid_progression",
            edition: Some(Edition::Paid),
            min_loop: Some(1),
            loop_day: None,
        },
    ]
}

/// Look a rule up by name in a gate table and evaluate it.
pub fn gate_open(
    table: &[GateRule],
    name: &str,
    edition: Edition,
    loop_counter: u32,
    loop_day: u8,
) -> Option<bool> {
    table
        .iter()
        .find(|r| r.name == name)
        .map(|r| r.is_open(edition, loop_counter, loop_day))
}

/// Dream-event id for `(loop, dayIndex)`, dayIndex in 1..=3:
/// `clamp(loop, 0, 4) * 3 + dayIndex` (census formula, 15 total).
pub fn dream_event_id(loop_counter: u32, day_index: u32) -> u32 {
    loop_counter.min(4) * 3 + day_index
}

/// Total dream events across the clamped loop range.
pub const DREAM_EVENT_TOTAL: u32 = 15;

/// The slice at which a day ends.
pub const DAY_END_SLICE: u8 = 10;

/// The special chaos-time slice.
pub const CHAOS_SLICE: u8 = 11;

/// The last day of a cycle (0-based).
pub const LAST_DAY: u8 = 6;

/// Whether the chaos stage for a loop is shipped: the loop's
/// chaos theme floor max, plus one, fits the dungeon floor cap
/// (census predicate, inputs as data).
pub fn chaos_stage_shipped(theme_floor_max: u32, dungeon_floor_cap: u32) -> bool {
    // Census shape: theme_floor_max + 1 <= dungeon_floor_cap,
    // written in the equivalent overflow-free form.
    theme_floor_max < dungeon_floor_cap
}

/// Per-day rewards banked at day end, by loop (census table).
/// Only days 0/2/4 bank anything.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DayRewards {
    pub magic_keys: i64,
    pub h_tama: i64,
    pub ink_exp: i64,
}

/// The census reward table, scaled by `loop_counter`.
pub fn day_end_rewards(loop_counter: u32, loop_day: u8) -> DayRewards {
    if !matches!(loop_day, 0 | 2 | 4) {
        return DayRewards::default();
    }
    match loop_counter {
        0 => DayRewards {
            magic_keys: 3,
            h_tama: 0,
            ink_exp: 0,
        },
        1 => DayRewards {
            magic_keys: 2,
            h_tama: 1,
            ink_exp: 0,
        },
        2 => DayRewards {
            magic_keys: if loop_day == 4 { 10 } else { 2 },
            h_tama: 0,
            ink_exp: 10_000,
        },
        3 => DayRewards {
            magic_keys: 0,
            h_tama: 0,
            ink_exp: 25_000,
        },
        _ => DayRewards {
            magic_keys: 1,
            h_tama: 1,
            ink_exp: 25_000,
        },
    }
}

/// Per-cycle state: reset by the leap (census list).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CycleState {
    pub magic_key: i64,
    pub ink_exp: i64,
    pub inmon_lv: i64,
    pub heart_rank: i64,
    pub use_hands_max: i64,
    pub study_power: [i64; 6],
    /// add_hp, add_atk, add_cooltime, add_range, add_hitback,
    /// add_speed, add_healtime, add_stuck, add_heal, add_seikan.
    pub buffs: [i64; 10],
}

impl Default for CycleState {
    fn default() -> Self {
        CycleState {
            magic_key: 0,
            ink_exp: 0,
            inmon_lv: 1,
            heart_rank: 0,
            use_hands_max: 0,
            study_power: [0; 6],
            buffs: [0; 10],
        }
    }
}

impl CycleState {
    /// The leap's per-cycle reset (census list, applied whole).
    pub fn reset_for_leap(&mut self) {
        *self = CycleState::default();
    }
}

/// Career state: persists across leaps (census: career totals,
/// unlocks, and story flags live in the master record).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CareerState {
    pub h_tama: i64,
    pub acme_count_total: i64,
    pub total_leaps: u64,
    /// Dream-event seen flags, indexed by dream-event id
    /// (ids run 1..=15; slot 0 is unused).
    pub dream_seen: [bool; 16],
    /// The chaos boss/theme permutation ("bag"): 12 slots.
    pub chaos_boss_perm: Option<[u8; 12]>,
    pub chaos_theme_cursor: u32,
    pub chaos_noise_win: bool,
}

/// What the day-end sequence decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DayEndOutcome {
    /// Ordinary day end: the day counter advanced.
    Advanced,
    /// A dream event is armed for the night (id in the payload).
    DreamEvent(u32),
    /// Day 6 ended: the pre-leap state is armed; the caller must
    /// resolve the forced battle / last dungeon, then leap.
    PreLeap,
    /// The machine was not at a day end; nothing changed.
    NotDayEnd,
}

/// The forced resolution armed at the end of day 6.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DaySixResolution {
    /// Loop 0 or free edition: the noise-defeat battle.
    NoiseDefeatBattle,
    /// Otherwise: the last dungeon.
    LastDungeon,
}

/// The result of running the leap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeapOutcome {
    /// Whether the chaos-shuffle gate let the counter increment.
    pub counter_incremented: bool,
    /// The loop whose dream events were unlocked (if any).
    pub dream_unlocked_for_loop: Option<u32>,
}

/// The time-loop machine. Explicitly owned; every mutation is a
/// named operation (no singleton web, X4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopMachine {
    edition: Edition,
    chaos_shuffle_enabled: bool,
    pub loop_counter: u32,
    pub loop_day: u8,
    pub loop_time: u8,
    /// Slices carried past a day end into the next day.
    pub loop_time_over: u8,
    pub cycle: CycleState,
    pub career: CareerState,
    /// A dream event armed and not yet consumed (0 = none).
    pub dream_event_active: u32,
    pre_leap_armed: bool,
}

impl LoopMachine {
    pub fn new(edition: Edition) -> Self {
        LoopMachine {
            edition,
            // The census build ships with the shuffle enabled.
            chaos_shuffle_enabled: true,
            loop_counter: 0,
            loop_day: 0,
            loop_time: 0,
            loop_time_over: 0,
            cycle: CycleState::default(),
            career: CareerState::default(),
            dream_event_active: 0,
            pre_leap_armed: false,
        }
    }

    pub fn edition(&self) -> Edition {
        self.edition
    }

    pub fn chaos_shuffle_enabled(&self) -> bool {
        self.chaos_shuffle_enabled
    }

    pub fn set_chaos_shuffle_enabled(&mut self, enabled: bool) {
        self.chaos_shuffle_enabled = enabled;
    }

    pub fn pre_leap_armed(&self) -> bool {
        self.pre_leap_armed
    }

    /// Slice 11 is chaos time (census `IsChaosTime`).
    pub fn is_chaos_time(&self) -> bool {
        self.loop_time == CHAOS_SLICE
    }

    /// Chaos night: day 6 at chaos time.
    pub fn is_chaos_night(&self) -> bool {
        self.loop_day == LAST_DAY && self.is_chaos_time()
    }

    /// The noise-defeat battle predicate: (loop 0 or free) and
    /// day 6 and chaos time (census predicate).
    pub fn is_noise_defeat_battle(&self) -> bool {
        (self.loop_counter == 0 || self.edition == Edition::Free)
            && self.loop_day == LAST_DAY
            && self.loop_time == CHAOS_SLICE
    }

    /// Advance time by `slices`, carrying overflow past the day
    /// end into `loop_time_over` exactly as the census day-end
    /// sequence does (time clamps at the day end; the overflow
    /// slice becomes the next day's starting time).
    pub fn advance_time(&mut self, slices: u8) {
        let total = self.loop_time as u16 + slices as u16;
        if total >= DAY_END_SLICE as u16 {
            self.loop_time_over = (total - DAY_END_SLICE as u16) as u8;
            self.loop_time = DAY_END_SLICE;
        } else {
            self.loop_time = total as u8;
        }
    }

    /// Enter chaos time directly (the night sequences set slice
    /// 11 when a dream event or the pre-leap state engages).
    pub fn enter_chaos_time(&mut self) {
        self.loop_time = CHAOS_SLICE;
    }

    /// Run the day-end sequence. Requires `loop_time` at the day
    /// end (10) or in chaos time (11, which first folds back to
    /// 10, census behaviour); otherwise `NotDayEnd`.
    ///
    /// `dream_scene_available` is the data-side fact of whether
    /// a dream scene exists for tonight's index (the census
    /// `GetDreamSceneNum(loop, dayIndex) > 0` check).
    pub fn end_day(&mut self, dream_scene_available: bool) -> DayEndOutcome {
        if self.loop_time == CHAOS_SLICE {
            // Chaos-time day end: the leap path is armed and the
            // slice folds back to the day end.
            self.loop_time = DAY_END_SLICE;
            self.pre_leap_armed = true;
            return DayEndOutcome::PreLeap;
        }
        if self.loop_time != DAY_END_SLICE {
            return DayEndOutcome::NotDayEnd;
        }
        // Bank the day's rewards first (census order).
        let rewards = day_end_rewards(self.loop_counter, self.loop_day);
        self.cycle.magic_key += rewards.magic_keys;
        self.cycle.ink_exp += rewards.ink_exp;
        self.career.h_tama += rewards.h_tama;

        if self.loop_day == LAST_DAY {
            self.pre_leap_armed = true;
            return DayEndOutcome::PreLeap;
        }
        // Dream gate as data: day 0 edition-free, days 2/4 paid.
        let table = standard_gate_table();
        let dream_rule = match self.loop_day {
            0 => Some("dream_event_day0"),
            2 => Some("dream_event_day2"),
            4 => Some("dream_event_day4"),
            _ => None,
        };
        let mut outcome = DayEndOutcome::Advanced;
        if let Some(name) = dream_rule {
            let open = gate_open(&table, name, self.edition, self.loop_counter, self.loop_day)
                .unwrap_or(false);
            if open && dream_scene_available {
                let day_index = self.loop_day as u32 / 2 + 1;
                let id = dream_event_id(self.loop_counter, day_index);
                self.dream_event_active = id;
                outcome = DayEndOutcome::DreamEvent(id);
            }
        }
        self.loop_day += 1;
        self.loop_time = self.loop_time_over;
        self.loop_time_over = 0;
        outcome
    }

    /// Consume the armed dream event: mark it seen (career) and
    /// clear the active slot. Returns the consumed id, if any.
    pub fn consume_dream_event(&mut self) -> Option<u32> {
        if self.dream_event_active == 0 {
            return None;
        }
        let id = self.dream_event_active;
        if (id as usize) < self.career.dream_seen.len() {
            self.career.dream_seen[id as usize] = true;
        }
        self.dream_event_active = 0;
        Some(id)
    }

    /// Which forced resolution the armed day-6 end leads to.
    pub fn day_six_resolution(&self) -> DaySixResolution {
        if self.loop_counter == 0 || self.edition == Edition::Free {
            DaySixResolution::NoiseDefeatBattle
        } else {
            DaySixResolution::LastDungeon
        }
    }

    /// Unlock the dream events for `loop` (day indices 1..=3),
    /// career-persistent (census `UnlockDreamEventsForLoop`;
    /// loops outside 0..=4 unlock nothing).
    pub fn unlock_dream_events_for_loop(&mut self, loop_counter: u32) {
        if loop_counter > 4 {
            return;
        }
        for day_index in 1..=3u32 {
            let id = dream_event_id(loop_counter, day_index) as usize;
            if id < self.career.dream_seen.len() {
                self.career.dream_seen[id] = true;
            }
        }
    }

    /// The leap itself (census `UI.TimeLeap` + its caller's
    /// day/time reset): clears the run, applies the
    /// chaos-shuffle increment gate, resets per-cycle state,
    /// and restarts at day 0, slice 0. Career state persists.
    ///
    /// `chaos_stage_shipped_now` is the shipped-stage fact for
    /// the current loop (see [`chaos_stage_shipped`]).
    pub fn time_leap(&mut self, chaos_stage_shipped_now: bool) -> LeapOutcome {
        let ending_loop = self.loop_counter;
        let gate_open = !self.chaos_shuffle_enabled
            || ((ending_loop == 0 || self.career.chaos_noise_win) && chaos_stage_shipped_now);
        let mut outcome = LeapOutcome {
            counter_incremented: false,
            dream_unlocked_for_loop: None,
        };
        if gate_open {
            self.unlock_dream_events_for_loop(ending_loop);
            self.loop_counter += 1;
            self.career.total_leaps += 1;
            outcome.counter_incremented = true;
            outcome.dream_unlocked_for_loop = Some(ending_loop);
        }
        self.career.chaos_noise_win = false;
        self.cycle.reset_for_leap();
        self.loop_day = 0;
        self.loop_time = 0;
        self.loop_time_over = 0;
        self.dream_event_active = 0;
        self.pre_leap_armed = false;
        outcome
    }

    /// Generate the chaos boss/theme bag (census
    /// `BuildChaosThemeBag`): three shuffled permutations of the
    /// four colours in a 12-slot bag, retried (up to 64 draws)
    /// until no two cyclically adjacent slots match AND the boss
    /// slots 2/5/8/11 carry all four colours; falls back to a
    /// repeated single permutation. Resets the theme cursor.
    pub fn generate_chaos_bag(&mut self, rng: &mut GameRng) {
        fn shuffled(rng: &mut GameRng) -> [u8; 4] {
            let mut perm = [0u8, 1, 2, 3];
            for i in (1..4).rev() {
                let j = rng.range_int(0, i as i64 + 1) as usize;
                perm.swap(i, j);
            }
            perm
        }
        let mut fallback: Option<[u8; 12]> = None;
        for _ in 0..64 {
            let mut bag = [0u8; 12];
            for chunk in 0..3 {
                bag[chunk * 4..chunk * 4 + 4].copy_from_slice(&shuffled(rng));
            }
            if fallback.is_none() {
                fallback = Some(bag);
            }
            let no_adjacent = (0..12).all(|k| bag[k] != bag[(k + 1) % 12]);
            if !no_adjacent {
                continue;
            }
            let mut boss_mask = 0u8;
            for slot in [2usize, 5, 8, 11] {
                boss_mask |= 1 << bag[slot];
            }
            if boss_mask == 0b1111 {
                self.career.chaos_boss_perm = Some(bag);
                self.career.chaos_theme_cursor = 0;
                return;
            }
        }
        let perm = shuffled(rng);
        let mut bag = [0u8; 12];
        for chunk in 0..3 {
            bag[chunk * 4..chunk * 4 + 4].copy_from_slice(&perm);
        }
        let _ = fallback;
        self.career.chaos_boss_perm = Some(bag);
        self.career.chaos_theme_cursor = 0;
    }

    /// The bag colour at a cyclic index (cursor arithmetic is
    /// modulo 12, census `ChaosBagIndex`); 0 when no bag exists.
    pub fn chaos_bag_color(&self, index: i64) -> u8 {
        match self.career.chaos_boss_perm {
            Some(bag) => bag[index.rem_euclid(12) as usize],
            None => 0,
        }
    }

    /// Advance the chaos theme cursor by one bag slot.
    pub fn advance_chaos_cursor(&mut self) {
        self.career.chaos_theme_cursor = ((self.career.chaos_theme_cursor as i64 + 1) % 12) as u32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paid_at(day: u8) -> LoopMachine {
        let mut m = LoopMachine::new(Edition::Paid);
        m.loop_day = day;
        m.loop_time = DAY_END_SLICE;
        m
    }

    // --- The day-6 leap battery ---

    #[test]
    fn day6_end_arms_pre_leap_without_advancing_the_day() {
        let mut m = paid_at(6);
        assert_eq!(m.end_day(false), DayEndOutcome::PreLeap);
        assert!(m.pre_leap_armed());
        assert_eq!(m.loop_day, 6);
    }

    #[test]
    fn day6_resolution_is_noise_defeat_on_loop0_even_paid() {
        let m = paid_at(6);
        assert_eq!(m.day_six_resolution(), DaySixResolution::NoiseDefeatBattle);
    }

    #[test]
    fn day6_resolution_is_noise_defeat_for_free_on_later_loops() {
        let mut m = LoopMachine::new(Edition::Free);
        m.loop_counter = 3;
        m.loop_day = 6;
        assert_eq!(m.day_six_resolution(), DaySixResolution::NoiseDefeatBattle);
    }

    #[test]
    fn day6_resolution_is_last_dungeon_for_paid_past_loop0() {
        let mut m = paid_at(6);
        m.loop_counter = 2;
        assert_eq!(m.day_six_resolution(), DaySixResolution::LastDungeon);
    }

    #[test]
    fn leap_resets_cycle_state_and_restarts_the_clock() {
        let mut m = paid_at(6);
        m.cycle.magic_key = 9;
        m.cycle.ink_exp = 1234;
        m.cycle.inmon_lv = 7;
        m.cycle.heart_rank = 3;
        m.cycle.study_power = [1, 2, 3, 4, 5, 6];
        m.cycle.buffs = [9; 10];
        m.career.h_tama = 5;
        let out = m.time_leap(true);
        assert!(out.counter_incremented);
        assert_eq!(m.loop_counter, 1);
        assert_eq!(m.loop_day, 0);
        assert_eq!(m.loop_time, 0);
        assert_eq!(m.cycle, CycleState::default());
        assert_eq!(m.cycle.inmon_lv, 1);
        // Career persists across the leap.
        assert_eq!(m.career.h_tama, 5);
        assert_eq!(m.career.total_leaps, 1);
    }

    #[test]
    fn full_week_walks_to_the_leap() {
        // Seven day-ends from day 0: days 0..5 advance, day 6 arms
        // the leap; the leap restarts at day 0 of the next loop.
        let mut m = LoopMachine::new(Edition::Paid);
        for day in 0..6u8 {
            m.loop_time = DAY_END_SLICE;
            assert_eq!(m.end_day(false), DayEndOutcome::Advanced, "day {day}");
            assert_eq!(m.loop_day, day + 1);
        }
        m.loop_time = DAY_END_SLICE;
        assert_eq!(m.end_day(false), DayEndOutcome::PreLeap);
        let out = m.time_leap(true);
        assert!(out.counter_incremented);
        assert_eq!((m.loop_counter, m.loop_day, m.loop_time), (1, 0, 0));
    }

    // --- Free/paid predicate shapes, as data gates ---

    #[test]
    fn dream_gate_day0_is_edition_free() {
        for edition in [Edition::Free, Edition::Paid] {
            let mut m = LoopMachine::new(edition);
            m.loop_time = DAY_END_SLICE;
            assert_eq!(m.end_day(true), DayEndOutcome::DreamEvent(1));
            assert_eq!(m.consume_dream_event(), Some(1));
            assert!(m.career.dream_seen[1]);
        }
    }

    #[test]
    fn dream_gate_days2_and_4_are_paid_only() {
        for day in [2u8, 4] {
            let mut free = LoopMachine::new(Edition::Free);
            free.loop_day = day;
            free.loop_time = DAY_END_SLICE;
            assert_eq!(free.end_day(true), DayEndOutcome::Advanced);
            assert_eq!(free.dream_event_active, 0);

            let mut paid = LoopMachine::new(Edition::Paid);
            paid.loop_day = day;
            paid.loop_time = DAY_END_SLICE;
            let expected = dream_event_id(0, day as u32 / 2 + 1);
            assert_eq!(paid.end_day(true), DayEndOutcome::DreamEvent(expected));
        }
    }

    #[test]
    fn dream_gate_needs_a_scene_and_an_even_day() {
        let mut m = paid_at(2);
        assert_eq!(m.end_day(false), DayEndOutcome::Advanced);
        let mut m = paid_at(1);
        assert_eq!(m.end_day(true), DayEndOutcome::Advanced);
        let mut m = paid_at(3);
        assert_eq!(m.end_day(true), DayEndOutcome::Advanced);
    }

    #[test]
    fn gate_table_shapes_are_data() {
        let table = standard_gate_table();
        // min_loop rules open exactly at their threshold.
        assert_eq!(
            gate_open(&table, "loop2_feature_gate", Edition::Free, 1, 0),
            Some(false)
        );
        assert_eq!(
            gate_open(&table, "loop2_feature_gate", Edition::Free, 2, 0),
            Some(true)
        );
        assert_eq!(
            gate_open(&table, "paid_progression", Edition::Free, 5, 0),
            Some(false)
        );
        assert_eq!(
            gate_open(&table, "paid_progression", Edition::Paid, 1, 0),
            Some(true)
        );
        assert_eq!(gate_open(&table, "no_such_rule", Edition::Paid, 0, 0), None);
    }

    #[test]
    fn dream_event_indexing_matches_the_census_formula() {
        assert_eq!(dream_event_id(0, 1), 1);
        assert_eq!(dream_event_id(0, 3), 3);
        assert_eq!(dream_event_id(1, 1), 4);
        assert_eq!(dream_event_id(4, 3), 15);
        // Loops past 4 clamp: the 15-event table is the whole table.
        assert_eq!(dream_event_id(9, 3), 15);
        assert_eq!(DREAM_EVENT_TOTAL, 15);
    }

    // --- Chaos-shuffle increment conditions ---

    #[test]
    fn leap_increments_when_shuffle_disabled_regardless() {
        let mut m = paid_at(6);
        m.loop_counter = 2;
        m.set_chaos_shuffle_enabled(false);
        // No boss win, stage not shipped: still increments.
        let out = m.time_leap(false);
        assert!(out.counter_incremented);
        assert_eq!(m.loop_counter, 3);
    }

    #[test]
    fn leap_increments_on_loop0_when_stage_shipped() {
        let mut m = paid_at(6);
        let out = m.time_leap(true);
        assert!(out.counter_incremented);
        assert_eq!(out.dream_unlocked_for_loop, Some(0));
        // Loop 0's three dream events were unlocked by the leap.
        assert!(m.career.dream_seen[1] && m.career.dream_seen[2] && m.career.dream_seen[3]);
    }

    #[test]
    fn leap_does_not_increment_on_loop0_when_stage_not_shipped() {
        let mut m = paid_at(6);
        let out = m.time_leap(false);
        assert!(!out.counter_incremented);
        assert_eq!(m.loop_counter, 0);
        assert_eq!(m.career.total_leaps, 0);
        // The cycle still resets and the clock restarts.
        assert_eq!((m.loop_day, m.loop_time), (0, 0));
    }

    #[test]
    fn leap_past_loop0_needs_the_chaos_noise_win() {
        let mut m = paid_at(6);
        m.loop_counter = 1;
        let out = m.time_leap(true);
        assert!(!out.counter_incremented);
        assert_eq!(m.loop_counter, 1);

        let mut m = paid_at(6);
        m.loop_counter = 1;
        m.career.chaos_noise_win = true;
        let out = m.time_leap(true);
        assert!(out.counter_incremented);
        assert_eq!(m.loop_counter, 2);
        // The win flag is consumed by the leap.
        assert!(!m.career.chaos_noise_win);
    }

    #[test]
    fn leap_past_loop0_with_win_still_needs_the_stage_shipped() {
        let mut m = paid_at(6);
        m.loop_counter = 1;
        m.career.chaos_noise_win = true;
        let out = m.time_leap(false);
        assert!(!out.counter_incremented);
    }

    #[test]
    fn chaos_stage_shipped_predicate_shape() {
        assert!(chaos_stage_shipped(4, 5));
        assert!(chaos_stage_shipped(0, 1));
        assert!(!chaos_stage_shipped(5, 5));
        assert!(!chaos_stage_shipped(9, 5));
    }

    #[test]
    fn chaos_time_and_noise_defeat_predicates() {
        let mut m = LoopMachine::new(Edition::Paid);
        m.loop_day = 6;
        m.enter_chaos_time();
        assert!(m.is_chaos_time());
        assert!(m.is_chaos_night());
        assert!(m.is_noise_defeat_battle()); // loop 0
        m.loop_counter = 1;
        assert!(!m.is_noise_defeat_battle()); // paid, past loop 0
        let mut free = LoopMachine::new(Edition::Free);
        free.loop_counter = 2;
        free.loop_day = 6;
        free.enter_chaos_time();
        assert!(free.is_noise_defeat_battle()); // free, any loop
    }

    #[test]
    fn chaos_bag_is_a_valid_bag_and_cursor_wraps() {
        let mut rng = GameRng::new();
        rng.seed(1234);
        let mut m = LoopMachine::new(Edition::Paid);
        m.generate_chaos_bag(&mut rng);
        let bag = m.career.chaos_boss_perm.expect("bag generated");
        // Each colour appears exactly three times (3 perms of 4).
        for colour in 0..4u8 {
            assert_eq!(bag.iter().filter(|&&c| c == colour).count(), 3);
        }
        assert_eq!(m.chaos_bag_color(0), bag[0]);
        assert_eq!(m.chaos_bag_color(12), bag[0]);
        assert_eq!(m.chaos_bag_color(-1), bag[11]);
        for _ in 0..12 {
            m.advance_chaos_cursor();
        }
        assert_eq!(m.career.chaos_theme_cursor, 0);
        // Deterministic: the same seed regenerates the same bag.
        let mut rng2 = GameRng::new();
        rng2.seed(1234);
        let mut m2 = LoopMachine::new(Edition::Paid);
        m2.generate_chaos_bag(&mut rng2);
        assert_eq!(m2.career.chaos_boss_perm, Some(bag));
    }

    // --- Time slices and rewards ---

    #[test]
    fn advance_time_clamps_at_day_end_and_carries_overflow() {
        let mut m = LoopMachine::new(Edition::Paid);
        m.advance_time(7);
        assert_eq!((m.loop_time, m.loop_time_over), (7, 0));
        m.advance_time(5);
        assert_eq!((m.loop_time, m.loop_time_over), (10, 2));
        assert_eq!(m.end_day(false), DayEndOutcome::Advanced);
        // The next day starts at the carried overflow slice.
        assert_eq!((m.loop_day, m.loop_time), (1, 2));
    }

    #[test]
    fn end_day_before_day_end_is_a_no_op() {
        let mut m = LoopMachine::new(Edition::Paid);
        m.advance_time(3);
        assert_eq!(m.end_day(true), DayEndOutcome::NotDayEnd);
        assert_eq!(m.loop_day, 0);
    }

    #[test]
    fn reward_table_matches_the_census() {
        assert_eq!(day_end_rewards(0, 0).magic_keys, 3);
        assert_eq!(
            day_end_rewards(1, 2),
            DayRewards {
                magic_keys: 2,
                h_tama: 1,
                ink_exp: 0
            }
        );
        assert_eq!(day_end_rewards(2, 2).magic_keys, 2);
        assert_eq!(day_end_rewards(2, 4).magic_keys, 10);
        assert_eq!(day_end_rewards(2, 4).ink_exp, 10_000);
        assert_eq!(day_end_rewards(3, 0).ink_exp, 25_000);
        assert_eq!(
            day_end_rewards(7, 4),
            DayRewards {
                magic_keys: 1,
                h_tama: 1,
                ink_exp: 25_000
            }
        );
        // Odd days bank nothing.
        assert_eq!(day_end_rewards(0, 1), DayRewards::default());
        assert_eq!(day_end_rewards(4, 6), DayRewards::default());
    }

    #[test]
    fn rewards_bank_into_cycle_and_career_by_kind() {
        let mut m = LoopMachine::new(Edition::Paid);
        m.loop_counter = 1;
        m.loop_day = 2;
        m.loop_time = DAY_END_SLICE;
        assert_eq!(m.end_day(false), DayEndOutcome::Advanced);
        assert_eq!(m.cycle.magic_key, 2); // cycle-side
        assert_eq!(m.cycle.ink_exp, 0);
        assert_eq!(m.career.h_tama, 1); // career-side
    }
}
