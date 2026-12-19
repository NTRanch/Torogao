//! Field/dungeon generation and the hands battle system (S2).
//!
//! Behaviour characterised by the code census: a dungeon run is
//! a floor (`floor` / `floor_max`) over a procedurally laid-out
//! field whose length is drawn inside the run's
//! `map_length_min..=map_length_max` band; combat is the
//! card-like "hands" system — a deck of hand units, each with an
//! attack value, a cooldown, and a lifetime (census hand fields:
//! `atk`, `cool_time_max`, `life_time = 300`), of which at most
//! `useHandsMax` (default 3) may be active at once.
//!
//! Everything here is integer and seeded: generation and battle
//! ticks draw only from the explicitly owned [`GameRng`], so a
//! generated floor and a fought battle replay identically on
//! every target. No floats enter state.

use crate::rng::GameRng;

/// What one generated field cell holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellKind {
    Empty,
    Enemy,
    Chest,
    Gate,
}

impl CellKind {
    pub fn id(self) -> u8 {
        match self {
            CellKind::Empty => 0,
            CellKind::Enemy => 1,
            CellKind::Chest => 2,
            CellKind::Gate => 3,
        }
    }
}

/// The parameters a floor is generated from (the run record's
/// floor / length band, census `RunData`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DungeonSpec {
    pub floor: u32,
    pub floor_max: u32,
    pub map_length_min: u32,
    pub map_length_max: u32,
}

/// One generated floor: a linear field of `map_length` cells,
/// ending at the floor's gate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DungeonFloor {
    pub floor: u32,
    pub map_length: u32,
    pub cells: Vec<CellKind>,
}

/// Generate one floor deterministically from `rng`: the length
/// is drawn inside the spec band, each cell is drawn from the
/// census-shaped distribution (mostly traversable field, then
/// enemies, chests, gates), and the final cell is always the
/// gate out of the floor.
pub fn generate_floor(rng: &mut GameRng, spec: &DungeonSpec) -> DungeonFloor {
    let lo = spec.map_length_min.max(1);
    let hi = spec.map_length_max.max(lo);
    let map_length = rng.range_int(lo as i64, hi as i64 + 1) as u32;
    let mut cells = Vec::with_capacity(map_length as usize);
    for _ in 0..map_length {
        let roll = rng.range_int(0, 100);
        cells.push(match roll {
            0..=44 => CellKind::Empty,
            45..=74 => CellKind::Enemy,
            75..=89 => CellKind::Chest,
            _ => CellKind::Gate,
        });
    }
    if let Some(last) = cells.last_mut() {
        *last = CellKind::Gate;
    }
    DungeonFloor {
        floor: spec.floor,
        map_length,
        cells,
    }
}

/// One hand in the deck: the census hand stats that decide a
/// fight (attack, cooldown, lifetime), as integers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandSpec {
    pub id: u32,
    pub atk: i64,
    pub cool_time_max_ticks: u32,
    pub life_time_ticks: u32,
}

impl HandSpec {
    /// The census defaults: base cooldown 20 ticks, lifetime
    /// 300 ticks.
    pub fn new(id: u32, atk: i64) -> Self {
        HandSpec {
            id,
            atk,
            cool_time_max_ticks: 20,
            life_time_ticks: 300,
        }
    }
}

/// A live (or cooling-down) hand instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandState {
    pub spec_index: usize,
    pub cool_remaining: u32,
    pub life_remaining: u32,
    pub active: bool,
}

/// One enemy: hit points plus a periodic strike (census enemy
/// attack-wait behaviour, in integer ticks).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Enemy {
    pub hp: i64,
    pub damage: i64,
    pub attack_period_ticks: u32,
    pub attack_wait: u32,
    pub active: bool,
}

impl Enemy {
    pub fn new(hp: i64, damage: i64, attack_period_ticks: u32) -> Self {
        Enemy {
            hp,
            damage,
            attack_period_ticks: attack_period_ticks.max(1),
            attack_wait: attack_period_ticks.max(1),
            active: hp > 0,
        }
    }
}

/// Why a deploy was refused; the battle is unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeployError {
    NoSuchHand,
    OnCooldown,
    FieldFull,
    BattleOver,
}

/// The hands battle: explicitly owned state, mutations only
/// through `deploy_hand` and `tick` (no singleton web, X4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Battle {
    player_hp: i64,
    max_active_hands: usize,
    deck: Vec<HandSpec>,
    hands: Vec<HandState>,
    enemies: Vec<Enemy>,
    tick_count: u64,
    hands_fired: u64,
}

impl Battle {
    /// A battle over a deck and an enemy line. `max_active_hands`
    /// is the census `useHandsMax` (default 3 in the source's
    /// fresh state).
    pub fn new(deck: Vec<HandSpec>, enemies: Vec<Enemy>, player_hp: i64) -> Self {
        Battle::with_max_active(deck, enemies, player_hp, 3)
    }

    pub fn with_max_active(
        deck: Vec<HandSpec>,
        enemies: Vec<Enemy>,
        player_hp: i64,
        max_active_hands: usize,
    ) -> Self {
        let hands = deck
            .iter()
            .enumerate()
            .map(|(i, _)| HandState {
                spec_index: i,
                cool_remaining: 0,
                life_remaining: 0,
                active: false,
            })
            .collect();
        Battle {
            player_hp,
            max_active_hands: max_active_hands.max(1),
            deck,
            hands,
            enemies,
            tick_count: 0,
            hands_fired: 0,
        }
    }

    pub fn player_hp(&self) -> i64 {
        self.player_hp
    }

    pub fn tick_count(&self) -> u64 {
        self.tick_count
    }

    pub fn hands_fired(&self) -> u64 {
        self.hands_fired
    }

    pub fn hands(&self) -> &[HandState] {
        &self.hands
    }

    pub fn enemies(&self) -> &[Enemy] {
        &self.enemies
    }

    pub fn active_hands(&self) -> usize {
        self.hands.iter().filter(|h| h.active).count()
    }

    /// Victory: every enemy is down.
    pub fn is_victory(&self) -> bool {
        self.enemies.iter().all(|e| !e.active)
    }

    /// Defeat: the player's hit points are exhausted.
    pub fn is_defeat(&self) -> bool {
        self.player_hp <= 0
    }

    pub fn is_over(&self) -> bool {
        self.is_victory() || self.is_defeat()
    }

    /// Fire the deck hand at `spec_index` at the first active
    /// enemy: it deals its `atk`, goes on cooldown for
    /// `cool_time_max_ticks`, and stays active for
    /// `life_time_ticks`. Returns the damage dealt.
    pub fn deploy_hand(&mut self, spec_index: usize) -> Result<i64, DeployError> {
        if self.is_over() {
            return Err(DeployError::BattleOver);
        }
        let spec = *self.deck.get(spec_index).ok_or(DeployError::NoSuchHand)?;
        let hand = self.hands[spec_index];
        if hand.cool_remaining > 0 {
            return Err(DeployError::OnCooldown);
        }
        if !hand.active && self.active_hands() >= self.max_active_hands {
            return Err(DeployError::FieldFull);
        }
        let target = self
            .enemies
            .iter_mut()
            .find(|e| e.active)
            .expect("battle not over implies an active enemy");
        target.hp -= spec.atk;
        if target.hp <= 0 {
            target.active = false;
        }
        let hand = &mut self.hands[spec_index];
        hand.cool_remaining = spec.cool_time_max_ticks;
        hand.life_remaining = spec.life_time_ticks;
        hand.active = true;
        self.hands_fired += 1;
        Ok(spec.atk)
    }

    /// Advance the battle one tick: cooldowns and lifetimes run
    /// down (a hand whose lifetime expires leaves the field),
    /// and each active enemy strikes when its attack wait
    /// reaches zero, then re-arms.
    pub fn tick(&mut self) {
        if self.is_over() {
            return;
        }
        self.tick_count += 1;
        for hand in &mut self.hands {
            if hand.cool_remaining > 0 {
                hand.cool_remaining -= 1;
            }
            if hand.active {
                if hand.life_remaining > 0 {
                    hand.life_remaining -= 1;
                }
                if hand.life_remaining == 0 {
                    hand.active = false;
                }
            }
        }
        for enemy in &mut self.enemies {
            if !enemy.active {
                continue;
            }
            if enemy.attack_wait > 0 {
                enemy.attack_wait -= 1;
            }
            if enemy.attack_wait == 0 {
                self.player_hp -= enemy.damage;
                enemy.attack_wait = enemy.attack_period_ticks;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> DungeonSpec {
        DungeonSpec {
            floor: 1,
            floor_max: 5,
            map_length_min: 20,
            map_length_max: 40,
        }
    }

    #[test]
    fn floor_generation_is_deterministic_and_in_band() {
        let mut a = GameRng::new();
        a.seed(99);
        let mut b = GameRng::new();
        b.seed(99);
        let fa = generate_floor(&mut a, &spec());
        let fb = generate_floor(&mut b, &spec());
        assert_eq!(fa, fb);
        assert!((20..=40).contains(&fa.map_length));
        assert_eq!(fa.cells.len() as u32, fa.map_length);
        assert_eq!(fa.cells.last(), Some(&CellKind::Gate));
        // A different seed (almost surely) draws a different floor.
        let mut c = GameRng::new();
        c.seed(100);
        assert_ne!(generate_floor(&mut c, &spec()).cells, fa.cells);
    }

    #[test]
    fn deploy_deals_atk_and_starts_cooldown() {
        let deck = vec![HandSpec::new(0, 7)];
        let enemies = vec![Enemy::new(20, 1, 50)];
        let mut battle = Battle::new(deck, enemies, 30);
        assert_eq!(battle.deploy_hand(0), Ok(7));
        assert_eq!(battle.enemies()[0].hp, 13);
        assert_eq!(battle.deploy_hand(0), Err(DeployError::OnCooldown));
        assert_eq!(battle.deploy_hand(9), Err(DeployError::NoSuchHand));
    }

    #[test]
    fn cooldown_expires_after_its_ticks() {
        let mut spec = HandSpec::new(0, 5);
        spec.cool_time_max_ticks = 3;
        spec.life_time_ticks = 100;
        let mut battle = Battle::new(vec![spec], vec![Enemy::new(100, 0, 1000)], 10);
        battle.deploy_hand(0).unwrap();
        for _ in 0..3 {
            battle.tick();
        }
        assert_eq!(battle.deploy_hand(0), Ok(5));
    }

    #[test]
    fn active_hand_cap_is_enforced() {
        let deck = vec![
            HandSpec::new(0, 1),
            HandSpec::new(1, 1),
            HandSpec::new(2, 1),
        ];
        let mut battle = Battle::with_max_active(deck, vec![Enemy::new(100, 0, 1000)], 10, 2);
        battle.deploy_hand(0).unwrap();
        battle.deploy_hand(1).unwrap();
        assert_eq!(battle.deploy_hand(2), Err(DeployError::FieldFull));
    }

    #[test]
    fn hand_lifetime_expiry_frees_the_field() {
        let mut spec = HandSpec::new(0, 1);
        spec.life_time_ticks = 2;
        spec.cool_time_max_ticks = 0;
        let mut battle = Battle::with_max_active(vec![spec], vec![Enemy::new(100, 0, 1000)], 10, 1);
        battle.deploy_hand(0).unwrap();
        battle.tick();
        battle.tick();
        assert_eq!(battle.active_hands(), 0);
    }

    #[test]
    fn enemy_strikes_on_its_period_and_battle_ends() {
        let deck = vec![HandSpec::new(0, 10)];
        let enemies = vec![Enemy::new(10, 4, 2)];
        let mut battle = Battle::new(deck, enemies, 9);
        battle.tick(); // wait 2 -> 1
        assert_eq!(battle.player_hp(), 9);
        battle.tick(); // wait hits 0: strike for 4, re-arm
        assert_eq!(battle.player_hp(), 5);
        // Killing the enemy ends the battle in victory.
        assert_eq!(battle.deploy_hand(0), Ok(10));
        assert!(battle.is_victory());
        assert!(battle.is_over());
        assert_eq!(battle.deploy_hand(0), Err(DeployError::BattleOver));
    }

    #[test]
    fn defeat_when_player_hp_runs_out() {
        let mut battle = Battle::new(vec![HandSpec::new(0, 1)], vec![Enemy::new(100, 5, 1)], 5);
        battle.tick();
        assert!(battle.is_defeat());
    }
}
