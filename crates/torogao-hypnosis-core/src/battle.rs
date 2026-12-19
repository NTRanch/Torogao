//! Battle system (S4).
//!
//! The deterministic battle resolver: a pure function of (party
//! stats, ConfSkill 95, ConfMob 40, seed). All arithmetic is
//! integer (centisecond cooldowns, integer damage); the RNG is a
//! seeded splitmix64, so a bout replays byte-identically on every
//! run and target. Battle-side config tables are frozen in
//! `battle_data.rs` (generated from the extraction seat).
//! ConfPowerExp ≡ ConfSkillExp (S2 spec I-6): carried once as
//! `SKILL_EXP_LADDER`.

/// One ConfSkill row (fields the resolver consumes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Skill {
    pub id: &'static str,
    pub lv: i64,
    pub damage: i64,
    pub cd_centi: i64,
    pub hp: i64,
    pub add_shield: i64,
    pub price: i64,
    pub skill_type: &'static str,
    pub func: &'static str,
}

/// One ConfMob row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mob {
    pub id: &'static str,
    pub hp: i64,
    pub atk: i64,
    pub atk_cd_centi: i64,
    pub is_boss: bool,
    pub drop_rate: i64,
    pub atk_fun: &'static str,
}

/// One ConfSkillExp row (also ConfPowerExp — identical, carried once).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkillExpRow {
    pub lv: i64,
    pub exp: i64,
    pub price: i64,
}

pub fn skills() -> &'static [Skill] {
    crate::battle_data::SKILLS
}
pub fn mobs() -> &'static [Mob] {
    crate::battle_data::MOBS
}
pub fn skill(id: &str) -> Option<&'static Skill> {
    skills().iter().find(|s| s.id == id)
}
pub fn mob(id: &str) -> Option<&'static Mob> {
    mobs().iter().find(|m| m.id == id)
}

/// Seeded deterministic RNG (splitmix64).
#[derive(Debug, Clone)]
pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in [0, n).
    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next_u64() % n }
    }
}

/// A party member: base HP plus the skill it brings to the bout.
#[derive(Debug, Clone, Copy)]
pub struct PartyMember {
    pub hp: i64,
    pub skill: &'static Skill,
}

/// The outcome of a deterministic bout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoutOutcome {
    pub winner: &'static str, // "party" | "mob" | "draw"
    pub ticks: u64,
    pub party_hp_left: i64,
    pub mob_hp_left: i64,
    pub checksum: u64,
}

/// Resolve one bout. Time advances in 10-centisecond steps; each
/// combatant acts when its cooldown elapses. Damage varies by
/// ±10% from the seeded RNG (integer arithmetic). A bout is
/// capped at 100_000 steps, after which it is a draw.
pub fn resolve_bout(party: &[PartyMember], mob: &Mob, seed: u64) -> BoutOutcome {
    let mut rng = Rng::new(seed);
    let mut log = String::new();
    let mut mob_hp = mob.hp;
    let mut party_hp: Vec<i64> = party.iter().map(|p| p.hp + p.skill.hp).collect();
    let mut shield: Vec<i64> = party.iter().map(|p| p.skill.add_shield).collect();
    let mut skill_cd: Vec<i64> = party.iter().map(|_| 0).collect();
    let mut mob_cd: i64 = 0;
    let step: i64 = 10;
    let mut ticks: u64 = 0;
    let winner;
    loop {
        ticks += 1;
        if ticks > 100_000 {
            winner = "draw";
            break;
        }
        // Party acts.
        for i in 0..party.len() {
            if party_hp[i] <= 0 {
                continue;
            }
            skill_cd[i] -= step;
            if skill_cd[i] <= 0 {
                skill_cd[i] = party[i].skill.cd_centi.max(step);
                let var = 90 + rng.below(21) as i64; // 90..=110 %
                let dmg = party[i].skill.damage * var / 100;
                mob_hp -= dmg;
                log.push_str(&format!("t{ticks}:p{i}:{}:{}->{mob_hp}\n", party[i].skill.id, dmg));
                if mob_hp <= 0 {
                    break;
                }
            }
        }
        if mob_hp <= 0 {
            winner = "party";
            break;
        }
        // Mob acts: hits the first living member; shield absorbs.
        mob_cd -= step;
        if mob_cd <= 0 {
            mob_cd = mob.atk_cd_centi.max(step);
            if let Some(i) = party_hp.iter().position(|&h| h > 0) {
                let var = 90 + rng.below(21) as i64;
                let mut dmg = mob.atk * var / 100;
                let absorbed = shield[i].min(dmg);
                shield[i] -= absorbed;
                dmg -= absorbed;
                party_hp[i] -= dmg;
                log.push_str(&format!("t{ticks}:mob:{}:{}->{}\n", mob.id, dmg, party_hp[i]));
            }
        }
        if party_hp.iter().all(|&h| h <= 0) {
            winner = "mob";
            break;
        }
    }
    BoutOutcome {
        winner,
        ticks,
        party_hp_left: party_hp.iter().sum(),
        mob_hp_left: mob_hp,
        checksum: torogao_scene_spec::fnv1a(log.as_bytes()),
    }
}
