//! Deterministic replay (census A8, estate D-1397).
//!
//! A recorded input sequence drives one explicitly owned
//! [`GameState`] (phase machine + time-loop machine + dungeon
//! floor + hands battle + RNG). After the sequence, the state's
//! checksum — an FNV-1a 64 hash over a canonical little-endian
//! encoding of every state field — must be identical across
//! twin runs and across targets. The encoding uses only
//! integers with explicit byte order: no floats, no hash-map
//! iteration, no clock, no entropy, so there is nothing in it
//! that can differ between Linux, Android, and Windows builds.

use crate::battle::{Battle, DungeonFloor, DungeonSpec, Enemy, HandSpec, generate_floor};
use crate::phase::{Phase, PhaseMachine};
use crate::rng::GameRng;
use crate::time_loop::{Edition, LoopMachine};

/// One recorded input. A replay is a `Vec<Input>` applied in
/// order to a fresh [`GameState`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// Move the phase machine (rejected transitions are recorded
    /// as no-ops, exactly as the machine leaves state unchanged).
    SetPhase(Phase),
    /// Advance the loop clock by this many slices.
    AdvanceTime(u8),
    /// Run the day-end sequence (`dream_scene_available` is the
    /// data-side dream-scene fact for tonight).
    EndDay { dream_scene_available: bool },
    /// Consume the armed dream event, if any.
    ConsumeDreamEvent,
    /// Set the chaos-noise boss win flag (a battle outcome).
    SetChaosNoiseWin(bool),
    /// Run the leap with the shipped-stage fact for this loop.
    TimeLeap { chaos_stage_shipped: bool },
    /// Generate the dungeon floor for this seed into the state.
    GenerateFloor { seed: u32 },
    /// Deploy the deck hand at this index.
    DeployHand(usize),
    /// Advance the battle by this many ticks.
    BattleTicks(u32),
    /// Draw this many values from the state RNG (discarded;
    /// the RNG state itself is checksummed).
    RngDraws(u32),
}

/// The whole deterministic game state for S2: one owner, named
/// operations only (no singleton web, X4).
#[derive(Clone, Debug)]
pub struct GameState {
    phase: PhaseMachine,
    time_loop: LoopMachine,
    rng: GameRng,
    dungeon: Option<DungeonFloor>,
    battle: Battle,
}

impl GameState {
    /// A fresh state: title phase, loop 0 / day 0 / slice 0, the
    /// canonical demo deck and enemy line, RNG at `seed`.
    pub fn new(edition: Edition, seed: u32) -> Self {
        let mut rng = GameRng::new();
        rng.seed(seed);
        GameState {
            phase: PhaseMachine::new(),
            time_loop: LoopMachine::new(edition),
            rng,
            dungeon: None,
            battle: canonical_battle(),
        }
    }

    pub fn phase(&self) -> &PhaseMachine {
        &self.phase
    }

    pub fn time_loop(&self) -> &LoopMachine {
        &self.time_loop
    }

    pub fn battle(&self) -> &Battle {
        &self.battle
    }

    pub fn dungeon(&self) -> Option<&DungeonFloor> {
        self.dungeon.as_ref()
    }

    /// The raw RNG state (the DetChecksum sample's `rng`
    /// field, save0551 section 2f): the checksum seals it,
    /// this exposes it for the autoplay driver's event log.
    pub fn rng_state_raw(&self) -> u32 {
        self.rng.state_raw()
    }

    /// Apply one recorded input.
    pub fn apply(&mut self, input: Input) {
        match input {
            Input::SetPhase(to) => {
                let _ = self.phase.transition(to);
            }
            Input::AdvanceTime(slices) => self.time_loop.advance_time(slices),
            Input::EndDay {
                dream_scene_available,
            } => {
                self.time_loop.end_day(dream_scene_available);
            }
            Input::ConsumeDreamEvent => {
                self.time_loop.consume_dream_event();
            }
            Input::SetChaosNoiseWin(won) => {
                self.time_loop.career.chaos_noise_win = won;
            }
            Input::TimeLeap {
                chaos_stage_shipped,
            } => {
                self.time_loop.time_leap(chaos_stage_shipped);
            }
            Input::GenerateFloor { seed } => {
                let mut gen_rng = GameRng::new();
                gen_rng.seed(seed);
                self.dungeon = Some(generate_floor(
                    &mut gen_rng,
                    &DungeonSpec {
                        floor: 1,
                        floor_max: 5,
                        map_length_min: 20,
                        map_length_max: 40,
                    },
                ));
            }
            Input::DeployHand(index) => {
                let _ = self.battle.deploy_hand(index);
            }
            Input::BattleTicks(n) => {
                for _ in 0..n {
                    self.battle.tick();
                }
            }
            Input::RngDraws(n) => {
                for _ in 0..n {
                    self.rng.next_u32();
                }
            }
        }
    }

    /// Apply a whole recorded sequence, in order.
    pub fn apply_all(&mut self, inputs: &[Input]) {
        for &input in inputs {
            self.apply(input);
        }
    }

    /// The canonical state checksum (see module docs).
    pub fn checksum(&self) -> u64 {
        let mut h = Hasher::new();
        h.u8(self.phase.current().id());
        h.u8(self.phase.previous().map_or(0xFF, Phase::id));
        h.u64(self.phase.transitions_taken());
        let tl = &self.time_loop;
        h.u32(tl.loop_counter);
        h.u8(tl.loop_day);
        h.u8(tl.loop_time);
        h.u8(tl.loop_time_over);
        h.u32(tl.dream_event_active);
        h.i64(tl.cycle.magic_key);
        h.i64(tl.cycle.ink_exp);
        h.i64(tl.cycle.inmon_lv);
        h.i64(tl.cycle.heart_rank);
        h.i64(tl.cycle.use_hands_max);
        for v in tl.cycle.study_power {
            h.i64(v);
        }
        for v in tl.cycle.buffs {
            h.i64(v);
        }
        h.i64(tl.career.h_tama);
        h.i64(tl.career.acme_count_total);
        h.u64(tl.career.total_leaps);
        for seen in tl.career.dream_seen {
            h.bool(seen);
        }
        match tl.career.chaos_boss_perm {
            Some(bag) => {
                h.bool(true);
                for c in bag {
                    h.u8(c);
                }
            }
            None => h.bool(false),
        }
        h.u32(tl.career.chaos_theme_cursor);
        h.bool(tl.career.chaos_noise_win);
        h.u32(self.rng.state_raw());
        match &self.dungeon {
            Some(floor) => {
                h.bool(true);
                h.u32(floor.floor);
                h.u32(floor.map_length);
                for cell in &floor.cells {
                    h.u8(cell.id());
                }
            }
            None => h.bool(false),
        }
        let b = &self.battle;
        h.i64(b.player_hp());
        h.u64(b.tick_count());
        h.u64(b.hands_fired());
        for hand in b.hands() {
            h.u32(hand.cool_remaining);
            h.u32(hand.life_remaining);
            h.bool(hand.active);
        }
        for enemy in b.enemies() {
            h.i64(enemy.hp);
            h.u32(enemy.attack_wait);
            h.bool(enemy.active);
        }
        h.finish()
    }

    /// The checksum as fixed-width lowercase hex (the harness line).
    pub fn checksum_hex(&self) -> String {
        format!("{:016x}", self.checksum())
    }
}

/// The canonical battle every fresh state starts with: three
/// hands, two enemies. Part of the replay specification.
fn canonical_battle() -> Battle {
    let deck = vec![
        HandSpec::new(0, 7),
        HandSpec {
            id: 1,
            atk: 12,
            cool_time_max_ticks: 35,
            life_time_ticks: 300,
        },
        HandSpec {
            id: 2,
            atk: 4,
            cool_time_max_ticks: 10,
            life_time_ticks: 200,
        },
    ];
    let enemies = vec![Enemy::new(40, 2, 30), Enemy::new(25, 3, 45)];
    Battle::new(deck, enemies, 50)
}

/// The canonical recorded sequence: the S2 gate's replay subject.
/// It walks the phase flow, generates a floor, fights, runs a
/// full week to the day-6 leap, leaps, and starts the next loop.
pub fn canonical_script() -> Vec<Input> {
    use Phase::*;
    let mut v = vec![
        Input::SetPhase(Home),
        Input::SetPhase(FieldDungeon),
        Input::GenerateFloor { seed: 0xA51 },
        Input::DeployHand(0),
        Input::BattleTicks(20),
        Input::DeployHand(0),
        Input::DeployHand(2),
        Input::BattleTicks(40),
        Input::SetPhase(Home),
        Input::SetPhase(Classroom),
    ];
    // One full week: each day, advance to the day end and end it.
    for day in 0..7u8 {
        v.push(Input::AdvanceTime(10));
        v.push(Input::EndDay {
            dream_scene_available: day % 2 == 0,
        });
        v.push(Input::ConsumeDreamEvent);
        v.push(Input::RngDraws(3));
    }
    v.push(Input::SetChaosNoiseWin(false));
    v.push(Input::TimeLeap {
        chaos_stage_shipped: true,
    });
    // Second loop, two days in, with a fresh floor and a fight.
    v.push(Input::GenerateFloor { seed: 777 });
    v.push(Input::SetPhase(FieldDungeon));
    v.push(Input::DeployHand(1));
    v.push(Input::BattleTicks(15));
    v.push(Input::AdvanceTime(10));
    v.push(Input::EndDay {
        dream_scene_available: true,
    });
    v.push(Input::AdvanceTime(10));
    v.push(Input::EndDay {
        dream_scene_available: false,
    });
    v
}

/// Run a recorded sequence from a fresh state and return the
/// resulting state (checksum via [`GameState::checksum`]).
pub fn run_replay(edition: Edition, seed: u32, inputs: &[Input]) -> GameState {
    let mut state = GameState::new(edition, seed);
    state.apply_all(inputs);
    state
}

/// FNV-1a 64 over explicit little-endian encodings.
struct Hasher {
    state: u64,
}

impl Hasher {
    fn new() -> Self {
        Hasher {
            state: 0xcbf2_9ce4_8422_2325,
        }
    }

    fn byte(&mut self, b: u8) {
        self.state ^= b as u64;
        self.state = self.state.wrapping_mul(0x0000_0100_0000_01b3);
    }

    fn bytes(&mut self, bs: &[u8]) {
        for &b in bs {
            self.byte(b);
        }
    }

    fn bool(&mut self, v: bool) {
        self.byte(if v { 1 } else { 0 });
    }

    fn u8(&mut self, v: u8) {
        self.byte(v);
    }

    fn u32(&mut self, v: u32) {
        self.bytes(&v.to_le_bytes());
    }

    fn u64(&mut self, v: u64) {
        self.bytes(&v.to_le_bytes());
    }

    fn i64(&mut self, v: i64) {
        self.bytes(&v.to_le_bytes());
    }

    fn finish(&self) -> u64 {
        self.state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twin_runs_are_identical() {
        let script = canonical_script();
        let a = run_replay(Edition::Paid, 0xC0FFEE, &script);
        let b = run_replay(Edition::Paid, 0xC0FFEE, &script);
        assert_eq!(a.checksum(), b.checksum());
        assert_eq!(a.checksum_hex(), b.checksum_hex());
    }

    #[test]
    fn the_script_reaches_the_second_loop() {
        let script = canonical_script();
        let state = run_replay(Edition::Paid, 0xC0FFEE, &script);
        // The week ran, the leap incremented, two more days ran.
        assert_eq!(state.time_loop().loop_counter, 1);
        assert_eq!(state.time_loop().loop_day, 2);
        assert_eq!(state.time_loop().career.total_leaps, 1);
        assert!(state.dungeon().is_some());
    }

    #[test]
    fn different_inputs_give_different_checksums() {
        let mut script = canonical_script();
        let baseline = run_replay(Edition::Paid, 1, &script).checksum();
        script.push(Input::RngDraws(1));
        assert_ne!(run_replay(Edition::Paid, 1, &script).checksum(), baseline);
    }

    #[test]
    fn edition_changes_the_replay() {
        // A three-day script with no leap: paid arms (and the
        // consume banks) the day-2 dream event, free does not.
        // (In the full canonical script the leap's dream unlock
        // for loop 0 later converges the two editions' flags,
        // which is itself census behaviour.)
        let mut script = Vec::new();
        for _ in 0..3 {
            script.push(Input::AdvanceTime(10));
            script.push(Input::EndDay {
                dream_scene_available: true,
            });
            script.push(Input::ConsumeDreamEvent);
        }
        let paid = run_replay(Edition::Paid, 5, &script);
        let free = run_replay(Edition::Free, 5, &script);
        assert!(paid.time_loop().career.dream_seen[2]);
        assert!(!free.time_loop().career.dream_seen[2]);
        assert_ne!(paid.checksum(), free.checksum());
    }

    #[test]
    fn checksum_hex_is_fixed_width() {
        let state = GameState::new(Edition::Paid, 0);
        assert_eq!(state.checksum_hex().len(), 16);
    }
}
