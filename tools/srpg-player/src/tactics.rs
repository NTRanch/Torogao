//! The tactics core: the SRPG Studio formula layer of record
//! (measured from Dominant Tale's script corpus) over pack-defined
//! units, maps, and chapters. Deterministic: one seeded
//! xorshift64* stream, fixed draw order per strike (hit, crit,
//! drunk, Dominate invocation), no wall-clock, no hash-map
//! iteration in output paths.

use crate::json::Value;

// ------------------------------------------------------------ params

#[derive(Clone, Copy)]
pub struct Params {
    pub effective_factor: i32,
    pub critical_factor: i32,
    pub round_difference: i32,
    pub dominate_invocation: i32,
    pub exp_per_combat: i32,
    pub exp_kill_bonus: i32,
    pub exp_baseline: i32,
}

impl Default for Params {
    /// The stated values of record. The DataConfig originals live
    /// in the title's binary data layer (NOT-EXTRACTED); these are
    /// the playgate lane's stated parameters.
    fn default() -> Self {
        Params {
            effective_factor: 200,
            critical_factor: 300,
            round_difference: 4,
            dominate_invocation: 25,
            exp_per_combat: 30,
            exp_kill_bonus: 40,
            exp_baseline: 100,
        }
    }
}

// ------------------------------------------------------------ RNG

#[derive(Clone, Copy)]
pub struct Rng {
    pub state: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng {
            state: if seed == 0 { 0x9E3779B97F4A7C15 } else { seed },
        }
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545F4914F6CDD1D)
    }
    /// Uniform draw in [0, 100); true with probability `rate`%.
    /// Always consumes a draw, so the stream order is fixed.
    pub fn percent(&mut self, rate: i32) -> bool {
        let draw = (self.next_u64() % 100) as i32;
        draw < rate.clamp(0, 100)
    }
    pub fn range_inclusive(&mut self, lo: i32, hi: i32) -> i32 {
        if hi <= lo {
            return lo;
        }
        lo + (self.next_u64() % ((hi - lo + 1) as u64)) as i32
    }
}

/// Growth roll (record §3): floor(n/100) guaranteed plus a
/// Bernoulli(n mod 100) chance of one more, sign-preserving.
pub fn growth_roll(rng: &mut Rng, n: i32) -> i32 {
    let sign = n.signum();
    let a = n.abs();
    let mut gain = a / 100;
    let rem = a % 100;
    if rem > 0 && rng.percent(rem) {
        gain += 1;
    }
    sign * gain
}

pub fn levels_gained(before: i32, after: i32, baseline: i32) -> i32 {
    (after.div_euclid(baseline) - before.div_euclid(baseline)).max(0)
}

// ------------------------------------------------------------ units

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Player,
    Enemy,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Skill {
    Dominate,
    Bypass,
    HalveAttack,
    HalveAttackBreak,
    Drunk(i32, i32),
}

#[derive(Clone, Debug)]
pub struct Weapon {
    pub name: String,
    pub power: i32,
    pub hit: i32,
    pub crit: i32,
    pub magic: bool,
    pub min_range: i32,
    pub max_range: i32,
    pub effective_against: Option<String>,
    pub no_guard: bool,
    pub hp_minimum: bool,
}

impl Weapon {
    pub fn in_range(&self, dist: i32) -> bool {
        dist >= self.min_range && dist <= self.max_range
    }
}

#[derive(Clone, Debug)]
pub struct Unit {
    pub name: String,
    pub side: Side,
    pub class_name: String,
    pub class_tag: String,
    pub level: i32,
    pub exp: i32,
    pub hp: i32,
    pub max_hp: i32,
    pub pow: i32,
    pub mag: i32,
    pub ski: i32,
    pub spd: i32,
    pub luk: i32,
    pub def: i32,
    pub mdf: i32,
    pub mov: i32,
    pub weapon: Weapon,
    pub growths: [i32; 8],
    pub skills: Vec<Skill>,
    pub vulneraries: i32,
    pub vulnerary_heal: i32,
    pub x: i32,
    pub y: i32,
    pub acted: bool,
    pub commander: bool,
    pub immortal: bool,
}

impl Unit {
    pub fn alive(&self) -> bool {
        self.hp > 0
    }
    pub fn has_skill(&self, s: Skill) -> bool {
        self.skills.contains(&s)
    }
    pub fn drunk_range(&self) -> Option<(i32, i32)> {
        self.skills.iter().find_map(|s| match s {
            Skill::Drunk(lo, hi) => Some((*lo, *hi)),
            _ => None,
        })
    }
}

// ------------------------------------------------------ calculators

/// Attack power: unit stat (Pow, or Mag for a magic weapon) +
/// weapon power; the effective bonus rescales only the weapon
/// component. Returns (power, effective_applied).
pub fn attack_power(a: &Unit, params: &Params, d: &Unit) -> (i32, bool) {
    let stat = if a.weapon.magic { a.mag } else { a.pow };
    let mut power = stat + a.weapon.power;
    let effective = a.weapon.effective_against.as_deref() == Some(d.class_tag.as_str())
        && params.effective_factor != 100;
    if effective {
        power = (power - a.weapon.power) + a.weapon.power * params.effective_factor / 100;
    }
    (power, effective)
}

/// Defense against an attacker: Def for physical, Mdf for magic;
/// the attacker's Bypass (Defense-Crush) skill scales it by 0.5
/// with halves rounding up; a NOGUARD weapon treats it as 0.
pub fn defense_value(a: &Unit, d: &Unit) -> (i32, bool, bool) {
    if a.weapon.no_guard {
        return (0, false, true);
    }
    let base = if a.weapon.magic { d.mdf } else { d.def };
    if a.has_skill(Skill::Bypass) {
        ((base + 1) / 2, true, false)
    } else {
        (base, false, false)
    }
}

/// Hit − avoid, clamped to [0, 100]; a result of 100 is capped to
/// 99 against an immortal target (and absolute-hit mode likewise).
pub fn hit_percent(a: &Unit, d: &Unit, absolute: bool) -> i32 {
    let mut hit = if absolute {
        100
    } else {
        (a.weapon.hit + a.ski) - (d.spd * 2 + d.luk)
    };
    hit = hit.clamp(0, 100);
    if d.immortal {
        hit = hit.min(99);
    }
    hit
}

/// Crit rate: weapon crit + Ski/2 − target crit-avoid (Luk),
/// clamped to [0, 100]; 0 when crits are not allowed.
pub fn crit_percent(a: &Unit, d: &Unit, allowed: bool) -> i32 {
    if !allowed {
        return 0;
    }
    (a.weapon.crit + a.ski / 2 - d.luk).clamp(0, 100)
}

/// Pursuit: 2 rounds when the attacker's agility lead meets the
/// round-difference parameter, else 1.
pub fn round_count(a: &Unit, d: &Unit, params: &Params) -> i32 {
    if a.spd - d.spd >= params.round_difference {
        2
    } else {
        1
    }
}

pub struct StrikeDamage {
    pub damage: i32,
    pub hp_minimum_capped: bool,
}

/// One strike's damage: pow − def; halved after defense when the
/// defender has HalveAttack (negated by the attacker's
/// HalveAttackBreak); crit multiplies after halving; Dominate
/// replaces the damage with the attacker's max HP; drunk scales
/// by a uniform integer percent; floored at 0; HPMINIMUM caps the
/// blow so the target keeps 1 HP.
pub fn strike_damage(
    a: &Unit,
    d: &Unit,
    params: &Params,
    crit: bool,
    drunk_roll: Option<i32>,
    dominate_invoked: bool,
) -> StrikeDamage {
    let (power, _) = attack_power(a, params, d);
    let (defense, _, _) = defense_value(a, d);
    let mut dmg = power - defense;
    if d.has_skill(Skill::HalveAttack) && !a.has_skill(Skill::HalveAttackBreak) {
        dmg = dmg.div_euclid(2);
    }
    if crit {
        dmg = dmg * params.critical_factor / 100;
    }
    if dominate_invoked {
        dmg = a.max_hp;
    }
    if let Some(scale) = drunk_roll {
        dmg = dmg * scale / 100;
    }
    let dmg = dmg.max(0);
    if a.weapon.hp_minimum {
        let capped = (d.hp - 1).max(0);
        if dmg > capped {
            return StrikeDamage {
                damage: capped,
                hp_minimum_capped: true,
            };
        }
    }
    StrikeDamage {
        damage: dmg,
        hp_minimum_capped: false,
    }
}

/// Damage-item damage (record §3): plus is the attacker's Mag for
/// a magic wand, else the item's fixed plus. FIXED ignores
/// defense, PHYSICS uses Def, MAGIC uses Mdf; floored at 0. A
/// 0-damage item hit is always-hit (a rule note; the battle core
/// has no item-attack command).
pub fn damage_item_damage(plus: i32, kind: &str, d: &Unit) -> i32 {
    let def = match kind {
        "FIXED" => 0,
        "PHYSICS" => d.def,
        "MAGIC" => d.mdf,
        _ => 0,
    };
    (plus - def).max(0)
}

/// Wand recovery: plus = floor(Mag / 3), capped by the SPECIFY cap
/// when present and by the missing-HP (MAX) cap.
pub fn wand_recovery(mag: i32, specify_cap: Option<i32>, missing_hp: i32) -> i32 {
    let mut heal = mag.div_euclid(3);
    if let Some(cap) = specify_cap {
        heal = heal.min(cap);
    }
    heal = heal.min(missing_hp.max(0));
    heal.max(0)
}

/// Sell price: floor((gold / 2) × limit / limitMax); an infinite
/// weapon (limitMax 0) sells at the full half price; a broken one
/// (limit 0) sells for 0.
pub fn sell_price(gold: i32, limit: i32, limit_max: i32) -> i32 {
    if limit <= 0 {
        return 0;
    }
    let half = gold.div_euclid(2);
    if limit_max <= 0 {
        return half;
    }
    (half * limit).div_euclid(limit_max)
}

// ------------------------------------------------------------ terrain

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Terrain {
    Plain,
    Forest,
    Water,
    Bridge,
    Fort,
}

impl Terrain {
    pub fn from_glyph(c: char) -> Terrain {
        match c {
            'F' => Terrain::Forest,
            '~' => Terrain::Water,
            'B' => Terrain::Bridge,
            'H' => Terrain::Fort,
            _ => Terrain::Plain,
        }
    }
    pub fn glyph(self) -> char {
        match self {
            Terrain::Plain => '.',
            Terrain::Forest => 'F',
            Terrain::Water => '~',
            Terrain::Bridge => 'B',
            Terrain::Fort => 'H',
        }
    }
    pub fn cost(self) -> Option<i32> {
        match self {
            Terrain::Plain | Terrain::Bridge | Terrain::Fort => Some(1),
            Terrain::Forest => Some(2),
            Terrain::Water => None,
        }
    }
    pub fn avoid(self) -> i32 {
        match self {
            Terrain::Forest | Terrain::Fort => 20,
            _ => 0,
        }
    }
    pub fn heal(self) -> i32 {
        match self {
            Terrain::Fort => 10,
            _ => 0,
        }
    }
}

// ------------------------------------------------------------ game

pub struct Chapter {
    pub name: String,
    pub objective: String,
    pub map: Vec<Vec<Terrain>>,
    pub width: i32,
    pub height: i32,
    pub party_deploy: Vec<(String, i32, i32)>,
    pub enemies: Vec<Unit>,
}

pub struct Pack {
    pub name: String,
    pub params: Params,
    pub seed: u64,
    pub party: Vec<Unit>,
    pub chapters: Vec<Chapter>,
}

pub struct Game {
    pub rng: Rng,
    pub params: Params,
    pub chapters: Vec<Chapter>,
    pub chapter_idx: usize,
    pub units: Vec<Unit>,
    pub turn: i32,
    pub combats: u32,
    pub over: bool,
    pub campaign_clear: bool,
}

impl Game {
    pub fn chapter(&self) -> &Chapter {
        &self.chapters[self.chapter_idx]
    }
    pub fn terrain_at(&self, x: i32, y: i32) -> Option<Terrain> {
        let ch = self.chapter();
        if x < 0 || y < 0 || x >= ch.width || y >= ch.height {
            None
        } else {
            Some(ch.map[y as usize][x as usize])
        }
    }
    pub fn unit_at(&self, x: i32, y: i32) -> Option<usize> {
        self.units
            .iter()
            .position(|u| u.alive() && u.x == x && u.y == y)
    }
    pub fn find_unit(&self, name: &str) -> Option<usize> {
        self.units
            .iter()
            .position(|u| u.alive() && u.name.eq_ignore_ascii_case(name))
    }
    /// Dijkstra over movement points; returns (x, y, cost).
    pub fn reachable(&self, idx: usize) -> Vec<(i32, i32, i32)> {
        let u = &self.units[idx];
        let ch = self.chapter();
        let mut best = vec![vec![i32::MAX; ch.width as usize]; ch.height as usize];
        let mut out = Vec::new();
        let mut stack = vec![(u.x, u.y, 0)];
        best[u.y as usize][u.x as usize] = 0;
        while let Some((x, y, c)) = stack.pop() {
            out.push((x, y, c));
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x + dx, y + dy);
                let Some(t) = self.terrain_at(nx, ny) else {
                    continue;
                };
                let Some(step) = t.cost() else { continue };
                let nc = c + step;
                if nc > u.mov {
                    continue;
                }
                if nc < best[ny as usize][nx as usize] {
                    best[ny as usize][nx as usize] = nc;
                    stack.push((nx, ny, nc));
                }
            }
        }
        out
    }
    pub fn can_stand(&self, idx: usize, x: i32, y: i32) -> bool {
        match self.unit_at(x, y) {
            Some(other) => other == idx,
            None => true,
        }
    }
    fn fort_heal(&mut self, idx: usize, log: &mut Vec<String>) {
        let (x, y, hp, max_hp, alive, name) = {
            let u = &self.units[idx];
            (u.x, u.y, u.hp, u.max_hp, u.alive(), u.name.clone())
        };
        let heal = self.terrain_at(x, y).map(|t| t.heal()).unwrap_or(0);
        if heal > 0 && alive && hp < max_hp {
            let after = (hp + heal).min(max_hp);
            self.units[idx].hp = after;
            log.push(format!(
                "FORT {name} heals {} (HP {hp} -> {after})",
                after - hp
            ));
        }
    }
}

fn strike(game: &mut Game, log: &mut Vec<String>, a: usize, d: usize) -> bool {
    let (aname, dname) = (game.units[a].name.clone(), game.units[d].name.clone());
    let t_avoid = game
        .terrain_at(game.units[d].x, game.units[d].y)
        .map(|t| t.avoid())
        .unwrap_or(0);
    let mut hit = hit_percent(&game.units[a], &game.units[d], false);
    hit = (hit - t_avoid).clamp(0, 100);
    let crit_rate = crit_percent(&game.units[a], &game.units[d], true);
    let (power, effective) = attack_power(&game.units[a], &game.params, &game.units[d]);
    let (defense, bypass, no_guard) = defense_value(&game.units[a], &game.units[d]);
    log.push(format!(
        "COMBAT {aname} -> {dname}: atk={power} def={defense} hit={hit} crit={crit_rate}"
    ));
    if effective {
        log.push("EFFECTIVE: weapon power rescaled".to_string());
    }
    if bypass {
        log.push(format!("SKILL Bypass: defense halved to {defense}"));
    }
    if no_guard {
        log.push("NOGUARD: defense treated as 0".to_string());
    }
    if !game.rng.percent(hit) {
        log.push(format!("STRIKE {aname} misses {dname}"));
        return false;
    }
    let crit = game.rng.percent(crit_rate);
    let drunk = game.units[a]
        .drunk_range()
        .map(|(lo, hi)| game.rng.range_inclusive(lo, hi));
    if let Some(scale) = drunk {
        log.push(format!("SKILL Drunk: damage scale {scale}%"));
    }
    let dominate = game.units[a].has_skill(Skill::Dominate)
        && game.rng.percent(game.params.dominate_invocation);
    if dominate {
        log.push(format!(
            "SKILL Dominate: damage set to attacker max HP {}",
            game.units[a].max_hp
        ));
    }
    let sd = strike_damage(
        &game.units[a],
        &game.units[d],
        &game.params,
        crit,
        drunk,
        dominate,
    );
    let dmg = sd.damage;
    if sd.hp_minimum_capped {
        log.push(format!(
            "HPMINIMUM: {aname}'s blow cannot kill — damage capped at {dmg}"
        ));
    }
    let before = game.units[d].hp;
    game.units[d].hp = (before - dmg).max(0);
    let crit_txt = if crit { " CRITICAL" } else { "" };
    let after = game.units[d].hp;
    log.push(format!(
        "STRIKE {aname} hits {dname} for {dmg}{crit_txt} (HP {before} -> {after})"
    ));
    if !game.units[d].alive() {
        log.push(format!("FALLEN {dname}"));
        return true;
    }
    false
}

fn award_exp(game: &mut Game, log: &mut Vec<String>, idx: usize, kill: bool) {
    if !game.units[idx].alive() || game.units[idx].side != Side::Player {
        return;
    }
    let gain = if kill {
        game.params.exp_per_combat + game.params.exp_kill_bonus
    } else {
        game.params.exp_per_combat
    };
    let before = game.units[idx].exp;
    game.units[idx].exp += gain;
    let name = game.units[idx].name.clone();
    let total = game.units[idx].exp;
    log.push(format!("EXP {name} +{gain} (total {total})"));
    let levels = levels_gained(before, total, game.params.exp_baseline);
    for _ in 0..levels {
        game.units[idx].level += 1;
        let g = game.units[idx].growths;
        let rolls: Vec<i32> = g.iter().map(|n| growth_roll(&mut game.rng, *n)).collect();
        let u = &mut game.units[idx];
        u.max_hp += rolls[0];
        u.hp += rolls[0];
        u.pow += rolls[1];
        u.mag += rolls[2];
        u.ski += rolls[3];
        u.spd += rolls[4];
        u.luk += rolls[5];
        u.def += rolls[6];
        u.mdf += rolls[7];
        log.push(format!(
            "LEVEL UP {name} -> Lv{}: HP+{} Pow+{} Mag+{} Ski+{} Spd+{} Luk+{} Def+{} Mdf+{}",
            u.level, rolls[0], rolls[1], rolls[2], rolls[3], rolls[4], rolls[5], rolls[6], rolls[7]
        ));
    }
}

/// Full combat: attacker strikes, defender counters if in range,
/// pursuit strikes per round count. Awards EXP on return.
pub fn combat(game: &mut Game, log: &mut Vec<String>, a: usize, d: usize) {
    game.combats += 1;
    let dist =
        (game.units[a].x - game.units[d].x).abs() + (game.units[a].y - game.units[d].y).abs();
    let a_rounds = round_count(&game.units[a], &game.units[d], &game.params);
    let d_rounds = round_count(&game.units[d], &game.units[a], &game.params);
    let d_can_counter = game.units[d].weapon.in_range(dist);
    let mut d_died = strike(game, log, a, d);
    if !d_died && d_can_counter {
        let a_died = strike(game, log, d, a);
        if a_died {
            award_exp(game, log, d, true);
            after_combat_checks(game, log);
            return;
        }
    }
    if !d_died && a_rounds == 2 && game.units[a].alive() {
        d_died = strike(game, log, a, d);
    }
    if !d_died && d_can_counter && d_rounds == 2 && game.units[d].alive() && game.units[a].alive() {
        let a_died = strike(game, log, d, a);
        if a_died {
            award_exp(game, log, d, true);
            after_combat_checks(game, log);
            return;
        }
    }
    if d_died {
        award_exp(game, log, a, true);
    } else {
        award_exp(game, log, a, false);
        if game.units[d].alive() && d_can_counter {
            award_exp(game, log, d, false);
        }
    }
    after_combat_checks(game, log);
}

fn after_combat_checks(game: &mut Game, log: &mut Vec<String>) {
    if game.over {
        return;
    }
    let player_commander_dead = game
        .units
        .iter()
        .any(|u| u.side == Side::Player && u.commander && !u.alive());
    if player_commander_dead {
        game.over = true;
        log.push("GAME OVER: the commander has fallen".to_string());
        return;
    }
    let enemy_commander_alive = game
        .units
        .iter()
        .any(|u| u.side == Side::Enemy && u.commander && u.alive());
    let any_enemy_alive = game
        .units
        .iter()
        .any(|u| u.side == Side::Enemy && u.alive());
    if !enemy_commander_alive || !any_enemy_alive {
        let name = game.chapter().name.clone();
        log.push(format!("CHAPTER CLEAR: {name}"));
        if game.chapter_idx + 1 >= game.chapters.len() {
            game.campaign_clear = true;
            game.over = true;
            log.push("CAMPAIGN CLEAR".to_string());
        } else {
            advance_chapter(game, log);
        }
    }
}

fn advance_chapter(game: &mut Game, log: &mut Vec<String>) {
    // Party state carries: current stats, level, exp; HP restored.
    let mut party: Vec<Unit> = game
        .units
        .iter()
        .filter(|u| u.side == Side::Player)
        .cloned()
        .collect();
    game.chapter_idx += 1;
    let chapter = &game.chapters[game.chapter_idx];
    for u in party.iter_mut() {
        u.hp = u.max_hp;
        u.acted = false;
        if let Some((_, x, y)) = chapter.party_deploy.iter().find(|(n, _, _)| n == &u.name) {
            u.x = *x;
            u.y = *y;
        }
    }
    let mut units = party;
    units.extend(chapter.enemies.iter().cloned());
    game.units = units;
    game.turn = 1;
    log.push(format!(
        "CHAPTER START: {} — {}",
        chapter.name, chapter.objective
    ));
}

fn enemy_phase(game: &mut Game, log: &mut Vec<String>) {
    let enemy_ids: Vec<usize> = (0..game.units.len())
        .filter(|&i| game.units[i].side == Side::Enemy && game.units[i].alive())
        .collect();
    for idx in enemy_ids {
        if game.over {
            return;
        }
        if !game.units[idx].alive() {
            continue;
        }
        game.fort_heal(idx, log);
        let chapter_before = game.chapter_idx;
        // Attack from the current position when a target is in range.
        if let Some(target) = pick_target(game, idx) {
            combat(game, log, idx, target);
            if game.over || game.chapter_idx != chapter_before {
                return; // chapter transition rebuilt the roster
            }
            continue;
        }
        if game.units[idx].commander {
            continue; // commanders hold their ground
        }
        // Move toward the nearest living player unit: over the
        // reachable set, minimise (distance to that goal unit,
        // move cost, x, y); then attack if in range.
        let (ex, ey) = (game.units[idx].x, game.units[idx].y);
        let goal = game
            .units
            .iter()
            .enumerate()
            .filter(|(_, u)| u.side == Side::Player && u.alive())
            .min_by_key(|(i, u)| ((u.x - ex).abs() + (u.y - ey).abs(), *i))
            .map(|(_, u)| (u.x, u.y));
        let Some((gx, gy)) = goal else { continue };
        let reach = game.reachable(idx);
        let mut best: Option<(i32, i32, i32, i32)> = None;
        for (x, y, cost) in reach {
            if !game.can_stand(idx, x, y) {
                continue;
            }
            let key = ((x - gx).abs() + (y - gy).abs(), cost, x, y);
            if best.map(|b| key < b).unwrap_or(true) {
                best = Some(key);
            }
        }
        if let Some((_, _, x, y)) = best {
            let (fx, fy) = (game.units[idx].x, game.units[idx].y);
            if (x, y) != (fx, fy) {
                game.units[idx].x = x;
                game.units[idx].y = y;
                let name = game.units[idx].name.clone();
                log.push(format!("MOVE {name} ({fx},{fy}) -> ({x},{y})"));
            }
        }
        if let Some(target) = pick_target(game, idx) {
            combat(game, log, idx, target);
            if game.over || game.chapter_idx != chapter_before {
                return; // chapter transition rebuilt the roster
            }
        }
    }
}

/// The enemy target rule: among living player units inside the
/// attacker's weapon range, the nearest, then the weakest, then
/// roster order. (An implementation choice, named in the README;
/// the title's AI internals are not recovered.)
fn pick_target(game: &Game, idx: usize) -> Option<usize> {
    let u = &game.units[idx];
    let mut best: Option<(i32, i32, usize)> = None;
    for (i, t) in game.units.iter().enumerate() {
        if t.side != Side::Player || !t.alive() {
            continue;
        }
        let dist = (t.x - u.x).abs() + (t.y - u.y).abs();
        if !u.weapon.in_range(dist) {
            continue;
        }
        let key = (dist, t.hp, i);
        if best.map(|b| key < b).unwrap_or(true) {
            best = Some(key);
        }
    }
    best.map(|(_, _, i)| i)
}

// ------------------------------------------------------ pack parsing

fn need<'a>(
    v: &'a Value,
    ctx: &str,
) -> Result<&'a std::collections::BTreeMap<String, Value>, String> {
    v.as_obj()
        .ok_or_else(|| format!("{ctx}: expected an object"))
}

fn s_of(v: &Value, key: &str, ctx: &str) -> Result<String, String> {
    v.as_obj()
        .and_then(|o| o.get(key))
        .and_then(|x| x.as_str().map(|s| s.to_string()))
        .ok_or_else(|| format!("{ctx}: missing string field `{key}`"))
}

fn i_of(v: &Value, key: &str, default: i32, ctx: &str) -> Result<i32, String> {
    match v.as_obj().and_then(|o| o.get(key)) {
        None => Ok(default),
        Some(x) => x
            .num_i64()
            .map(|n| n as i32)
            .ok_or_else(|| format!("{ctx}: field `{key}` is not an integer")),
    }
}

fn b_of(v: &Value, key: &str, default: bool) -> bool {
    match v.as_obj().and_then(|o| o.get(key)) {
        Some(Value::Bool(b)) => *b,
        _ => default,
    }
}

fn parse_weapon(v: &Value, ctx: &str) -> Result<Weapon, String> {
    need(v, ctx)?;
    Ok(Weapon {
        name: s_of(v, "name", ctx)?,
        power: i_of(v, "power", 0, ctx)?,
        hit: i_of(v, "hit", 0, ctx)?,
        crit: i_of(v, "crit", 0, ctx)?,
        magic: b_of(v, "magic", false),
        min_range: i_of(v, "min_range", 1, ctx)?,
        max_range: i_of(v, "max_range", 1, ctx)?,
        effective_against: v
            .as_obj()
            .and_then(|o| o.get("effective_against"))
            .and_then(|x| x.as_str().map(|s| s.to_string())),
        no_guard: b_of(v, "no_guard", false),
        hp_minimum: b_of(v, "hp_minimum", false),
    })
}

fn parse_unit(v: &Value, ctx: &str) -> Result<Unit, String> {
    need(v, ctx)?;
    let side = match s_of(v, "side", ctx)?.as_str() {
        "player" => Side::Player,
        "enemy" => Side::Enemy,
        other => return Err(format!("{ctx}: unknown side `{other}`")),
    };
    let hp = i_of(v, "hp", 0, ctx)?;
    if hp <= 0 {
        return Err(format!("{ctx}: hp must be positive"));
    }
    let growths_raw = v
        .as_obj()
        .and_then(|o| o.get("growths"))
        .and_then(|g| g.as_arr_opt())
        .cloned()
        .unwrap_or_default();
    let mut growths = [0i32; 8];
    for (i, g) in growths_raw.iter().take(8).enumerate() {
        growths[i] = g.as_i64() as i32;
    }
    let mut skills = Vec::new();
    if let Some(arr) = v
        .as_obj()
        .and_then(|o| o.get("skills"))
        .and_then(|s| s.as_arr_opt())
    {
        for s in arr {
            match s {
                Value::Str(name) => skills.push(match name.as_str() {
                    "Dominate" => Skill::Dominate,
                    "Bypass" => Skill::Bypass,
                    "HalveAttack" => Skill::HalveAttack,
                    "HalveAttackBreak" => Skill::HalveAttackBreak,
                    other => return Err(format!("{ctx}: unknown skill `{other}`")),
                }),
                Value::Obj(_) => {
                    if let Some(d) = s.as_obj().and_then(|o| o.get("Drunk")) {
                        let pair = d
                            .as_arr_opt()
                            .ok_or_else(|| format!("{ctx}: Drunk skill needs [min, max]"))?;
                        let lo = pair.first().and_then(|x| x.num_i64()).unwrap_or(0) as i32;
                        let hi = pair.get(1).and_then(|x| x.num_i64()).unwrap_or(0) as i32;
                        skills.push(Skill::Drunk(lo, hi));
                    } else {
                        return Err(format!("{ctx}: unknown skill object"));
                    }
                }
                _ => return Err(format!("{ctx}: malformed skill entry")),
            }
        }
    }
    let weapon_v = v
        .as_obj()
        .and_then(|o| o.get("weapon"))
        .ok_or_else(|| format!("{ctx}: missing `weapon`"))?;
    Ok(Unit {
        name: s_of(v, "name", ctx)?,
        side,
        class_name: s_of(v, "class", ctx).unwrap_or_default(),
        class_tag: s_of(v, "tag", ctx).unwrap_or_default(),
        level: i_of(v, "level", 1, ctx)?,
        exp: 0,
        hp,
        max_hp: hp,
        pow: i_of(v, "pow", 0, ctx)?,
        mag: i_of(v, "mag", 0, ctx)?,
        ski: i_of(v, "ski", 0, ctx)?,
        spd: i_of(v, "spd", 0, ctx)?,
        luk: i_of(v, "luk", 0, ctx)?,
        def: i_of(v, "def", 0, ctx)?,
        mdf: i_of(v, "mdf", 0, ctx)?,
        mov: i_of(v, "mov", 0, ctx)?,
        weapon: parse_weapon(weapon_v, ctx)?,
        growths,
        skills,
        vulneraries: i_of(v, "vulneraries", 0, ctx)?,
        vulnerary_heal: i_of(v, "vulnerary_heal", 10, ctx)?,
        x: i_of(v, "x", 0, ctx)?,
        y: i_of(v, "y", 0, ctx)?,
        acted: false,
        commander: b_of(v, "commander", false),
        immortal: b_of(v, "immortal", false),
    })
}

pub fn parse_pack(text: &str) -> Result<Pack, String> {
    let root = crate::json::parse(text).map_err(|e| format!("pack JSON: {e}"))?;
    need(&root, "pack")?;
    let mut params = Params::default();
    if let Some(p) = root.as_obj().and_then(|o| o.get("params")) {
        params.effective_factor = i_of(p, "effective_factor", params.effective_factor, "params")?;
        params.critical_factor = i_of(p, "critical_factor", params.critical_factor, "params")?;
        params.round_difference = i_of(p, "round_difference", params.round_difference, "params")?;
        params.dominate_invocation = i_of(
            p,
            "dominate_invocation",
            params.dominate_invocation,
            "params",
        )?;
    }
    let party_raw = root
        .as_obj()
        .and_then(|o| o.get("party"))
        .and_then(|p| p.as_arr_opt())
        .ok_or("pack: missing `party` array")?;
    let mut party = Vec::new();
    for (i, u) in party_raw.iter().enumerate() {
        party.push(parse_unit(u, &format!("party[{i}]"))?);
    }
    if party.is_empty() {
        return Err("pack: the party is empty".to_string());
    }
    let chapters_raw = root
        .as_obj()
        .and_then(|o| o.get("chapters"))
        .and_then(|c| c.as_arr_opt())
        .ok_or("pack: missing `chapters` array")?;
    let mut chapters = Vec::new();
    for (ci, c) in chapters_raw.iter().enumerate() {
        let ctx = format!("chapters[{ci}]");
        need(c, &ctx)?;
        let rows: Vec<String> = c
            .as_obj()
            .and_then(|o| o.get("map"))
            .and_then(|m| m.as_arr_opt())
            .ok_or_else(|| format!("{ctx}: missing `map` rows"))?
            .iter()
            .map(|r| r.as_str().unwrap_or("").to_string())
            .collect();
        if rows.is_empty() || rows.iter().any(|r| r.len() != rows[0].len()) {
            return Err(format!("{ctx}: map rows are empty or ragged"));
        }
        let map: Vec<Vec<Terrain>> = rows
            .iter()
            .map(|r| r.chars().map(Terrain::from_glyph).collect())
            .collect();
        let mut deploy = Vec::new();
        if let Some(d) = c.as_obj().and_then(|o| o.get("party_deploy")) {
            if let Some(obj) = d.as_obj() {
                for (name, pos) in obj {
                    let pair = pos
                        .as_arr_opt()
                        .ok_or_else(|| format!("{ctx}: bad deploy for {name}"))?;
                    let x = pair.first().and_then(|v| v.num_i64()).unwrap_or(0) as i32;
                    let y = pair.get(1).and_then(|v| v.num_i64()).unwrap_or(0) as i32;
                    deploy.push((name.clone(), x, y));
                }
            }
        }
        let mut enemies = Vec::new();
        if let Some(units) = c
            .as_obj()
            .and_then(|o| o.get("units"))
            .and_then(|u| u.as_arr_opt())
        {
            for (i, u) in units.iter().enumerate() {
                enemies.push(parse_unit(u, &format!("{ctx}.units[{i}]"))?);
            }
        }
        chapters.push(Chapter {
            name: s_of(c, "name", &ctx)?,
            objective: s_of(c, "objective", &ctx).unwrap_or_default(),
            width: rows[0].len() as i32,
            height: rows.len() as i32,
            map,
            party_deploy: deploy,
            enemies,
        });
    }
    if chapters.is_empty() {
        return Err("pack: no chapters".to_string());
    }
    Ok(Pack {
        name: s_of(&root, "name", "pack").unwrap_or_else(|_| "pack".to_string()),
        params,
        seed: root
            .as_obj()
            .and_then(|o| o.get("seed"))
            .and_then(|s| s.num_i64())
            .unwrap_or(1) as u64,
        party,
        chapters,
    })
}

pub fn new_game(pack: Pack) -> Game {
    let mut units = pack.party.clone();
    units.extend(pack.chapters[0].enemies.iter().cloned());
    Game {
        rng: Rng::new(pack.seed),
        params: pack.params,
        chapters: pack.chapters,
        chapter_idx: 0,
        units,
        turn: 1,
        combats: 0,
        over: false,
        campaign_clear: false,
    }
}

// ------------------------------------------------------ save / load

fn unit_json(u: &Unit) -> String {
    let skills: Vec<String> = u
        .skills
        .iter()
        .map(|s| match s {
            Skill::Dominate => "\"Dominate\"".to_string(),
            Skill::Bypass => "\"Bypass\"".to_string(),
            Skill::HalveAttack => "\"HalveAttack\"".to_string(),
            Skill::HalveAttackBreak => "\"HalveAttackBreak\"".to_string(),
            Skill::Drunk(lo, hi) => format!("{{\"Drunk\":[{lo},{hi}]}}"),
        })
        .collect();
    let eff = u
        .weapon
        .effective_against
        .as_ref()
        .map(|s| format!("\"{s}\""))
        .unwrap_or_else(|| "null".to_string());
    format!(
        "{{\"name\":\"{}\",\"side\":\"{}\",\"class\":\"{}\",\"tag\":\"{}\",\"level\":{},\"exp\":{},\"hp\":{},\"max_hp\":{},\"pow\":{},\"mag\":{},\"ski\":{},\"spd\":{},\"luk\":{},\"def\":{},\"mdf\":{},\"mov\":{},\"growths\":[{}],\"skills\":[{}],\"vulneraries\":{},\"vulnerary_heal\":{},\"x\":{},\"y\":{},\"acted\":{},\"commander\":{},\"immortal\":{},\"weapon\":{{\"name\":\"{}\",\"power\":{},\"hit\":{},\"crit\":{},\"magic\":{},\"min_range\":{},\"max_range\":{},\"effective_against\":{},\"no_guard\":{},\"hp_minimum\":{}}}}}",
        u.name,
        if u.side == Side::Player {
            "player"
        } else {
            "enemy"
        },
        u.class_name,
        u.class_tag,
        u.level,
        u.exp,
        u.hp,
        u.max_hp,
        u.pow,
        u.mag,
        u.ski,
        u.spd,
        u.luk,
        u.def,
        u.mdf,
        u.mov,
        u.growths
            .iter()
            .map(|g| g.to_string())
            .collect::<Vec<_>>()
            .join(","),
        skills.join(","),
        u.vulneraries,
        u.vulnerary_heal,
        u.x,
        u.y,
        u.acted,
        u.commander,
        u.immortal,
        u.weapon.name,
        u.weapon.power,
        u.weapon.hit,
        u.weapon.crit,
        u.weapon.magic,
        u.weapon.min_range,
        u.weapon.max_range,
        eff,
        u.weapon.no_guard,
        u.weapon.hp_minimum,
    )
}

fn save_state(game: &Game) -> String {
    let units: Vec<String> = game.units.iter().map(unit_json).collect();
    format!(
        "{{\"chapter\":{},\"turn\":{},\"rng\":\"{:016x}\",\"combats\":{},\"over\":{},\"campaign_clear\":{},\"units\":[{}]}}",
        game.chapter_idx,
        game.turn,
        game.rng.state,
        game.combats,
        game.over,
        game.campaign_clear,
        units.join(",")
    )
}

fn unit_from_save(v: &Value, ctx: &str) -> Result<Unit, String> {
    let mut u = parse_unit(v, ctx)?;
    u.exp = i_of(v, "exp", 0, ctx)?;
    u.max_hp = i_of(v, "max_hp", u.hp, ctx)?;
    u.acted = b_of(v, "acted", false);
    Ok(u)
}

fn load_state(game: &mut Game, text: &str) -> Result<(), String> {
    let root = crate::json::parse(text).map_err(|e| format!("save JSON: {e}"))?;
    let chapter = root
        .as_obj()
        .and_then(|o| o.get("chapter"))
        .and_then(|c| c.num_i64())
        .ok_or("save: missing chapter")? as usize;
    if chapter >= game.chapters.len() {
        return Err(format!("save: chapter {chapter} is outside the pack"));
    }
    let units_raw = root
        .as_obj()
        .and_then(|o| o.get("units"))
        .and_then(|u| u.as_arr_opt())
        .ok_or("save: missing units")?;
    let mut units = Vec::new();
    for (i, u) in units_raw.iter().enumerate() {
        units.push(unit_from_save(u, &format!("save.units[{i}]"))?);
    }
    game.chapter_idx = chapter;
    game.turn = i_of(&root, "turn", 1, "save")?;
    game.combats = i_of(&root, "combats", 0, "save")? as u32;
    // The RNG state is stored as a hex string: the JSON parser
    // reads numbers as f64, which cannot carry a u64 exactly.
    let rng_hex = root
        .as_obj()
        .and_then(|o| o.get("rng"))
        .and_then(|r| r.as_str())
        .ok_or("save: missing rng state")?;
    game.rng.state =
        u64::from_str_radix(rng_hex, 16).map_err(|_| "save: rng state is not hex".to_string())?;
    game.over = b_of(&root, "over", false);
    game.campaign_clear = b_of(&root, "campaign_clear", false);
    game.units = units;
    Ok(())
}

// ------------------------------------------------------ script mode

fn status_lines(game: &Game) -> Vec<String> {
    let mut out = vec![format!(
        "chapter {} \"{}\" turn {} combats {}",
        game.chapter_idx + 1,
        game.chapter().name,
        game.turn,
        game.combats
    )];
    for u in &game.units {
        if !u.alive() {
            out.push(format!("UNIT {} FALLEN", u.name));
            continue;
        }
        out.push(format!(
            "UNIT {} {} Lv{} HP {}/{} Pow {} Mag {} Ski {} Spd {} Luk {} Def {} Mdf {} Mov {} @ ({},{}) {} vuln {} {}",
            u.name,
            if u.side == Side::Player { "player" } else { "enemy" },
            u.level,
            u.hp,
            u.max_hp,
            u.pow,
            u.mag,
            u.ski,
            u.spd,
            u.luk,
            u.def,
            u.mdf,
            u.mov,
            u.x,
            u.y,
            u.weapon.name,
            u.vulneraries,
            if u.acted { "acted" } else { "ready" },
        ));
    }
    out
}

fn map_lines(game: &Game) -> Vec<String> {
    let ch = game.chapter();
    let mut out = Vec::new();
    for y in 0..ch.height {
        let mut row = String::new();
        for x in 0..ch.width {
            let c = match game.unit_at(x, y) {
                Some(i) => {
                    let u = &game.units[i];
                    let first = u.name.chars().next().unwrap_or('?');
                    if u.side == Side::Player {
                        first.to_ascii_uppercase()
                    } else {
                        first.to_ascii_lowercase()
                    }
                }
                None => ch.map[y as usize][x as usize].glyph(),
            };
            row.push(c);
        }
        out.push(row);
    }
    out
}

pub fn run_pack_script(pack_text: &str, script: &str) -> (Vec<String>, Result<(), String>) {
    let mut log: Vec<String> = Vec::new();
    let pack = match parse_pack(pack_text) {
        Ok(p) => p,
        Err(e) => return (log, Err(e)),
    };
    let mut game = new_game(pack);
    log.push(format!(
        "CHAPTER START: {} — {}",
        game.chapter().name,
        game.chapter().objective
    ));
    let mut save: Option<String> = None;
    let result = run_script_lines(&mut game, &mut log, &mut save, script);
    match result {
        Ok(()) => {
            log.push(format!(
                "final: chapter={} turn={} combats={} over={} campaign_clear={}",
                game.chapter_idx + 1,
                game.turn,
                game.combats,
                game.over,
                game.campaign_clear
            ));
            log.push("SCRIPT OK".to_string());
            (log, Ok(()))
        }
        Err(e) => (log, Err(e)),
    }
}

fn run_script_lines(
    game: &mut Game,
    log: &mut Vec<String>,
    save: &mut Option<String>,
    script: &str,
) -> Result<(), String> {
    for raw in script.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let fail = |msg: String| -> String { format!("script line `{line}`: {msg}") };
        let was_over = game.over;
        match parts[0] {
            "status" => log.extend(status_lines(game)),
            "map" => log.extend(map_lines(game)),
            "move" => {
                let name = parts
                    .get(1)
                    .ok_or_else(|| fail("move needs a unit".into()))?;
                let x: i32 = parts
                    .get(2)
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| fail("move needs x".into()))?;
                let y: i32 = parts
                    .get(3)
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| fail("move needs y".into()))?;
                let idx = game
                    .find_unit(name)
                    .ok_or_else(|| fail(format!("no living unit `{name}`")))?;
                if game.units[idx].side != Side::Player {
                    return Err(fail("only player units take move orders".into()));
                }
                if game.units[idx].acted {
                    return Err(fail(format!("{name} has already acted")));
                }
                if !game
                    .reachable(idx)
                    .iter()
                    .any(|&(rx, ry, _)| rx == x && ry == y)
                    || !game.can_stand(idx, x, y)
                {
                    return Err(fail(format!("{name} cannot reach ({x},{y})")));
                }
                let (fx, fy) = (game.units[idx].x, game.units[idx].y);
                game.units[idx].x = x;
                game.units[idx].y = y;
                log.push(format!("MOVE {name} ({fx},{fy}) -> ({x},{y})"));
            }
            "attack" => {
                let name = parts
                    .get(1)
                    .ok_or_else(|| fail("attack needs a unit".into()))?;
                let tname = parts
                    .get(2)
                    .ok_or_else(|| fail("attack needs a target".into()))?;
                let a = game
                    .find_unit(name)
                    .ok_or_else(|| fail(format!("no living unit `{name}`")))?;
                let d = game
                    .find_unit(tname)
                    .ok_or_else(|| fail(format!("no living unit `{tname}`")))?;
                if game.units[a].side != Side::Player {
                    return Err(fail("only player units take attack orders".into()));
                }
                if game.units[a].acted {
                    return Err(fail(format!("{name} has already acted")));
                }
                let dist = (game.units[a].x - game.units[d].x).abs()
                    + (game.units[a].y - game.units[d].y).abs();
                if !game.units[a].weapon.in_range(dist) {
                    return Err(fail(format!(
                        "{name} cannot reach {tname} at distance {dist}"
                    )));
                }
                let chapter_before = game.chapter_idx;
                let aname = game.units[a].name.clone();
                combat(game, log, a, d);
                if game.chapter_idx == chapter_before
                    && a < game.units.len()
                    && game.units[a].name == aname
                    && game.units[a].alive()
                {
                    game.units[a].acted = true;
                }
            }
            "item" => {
                let name = parts
                    .get(1)
                    .ok_or_else(|| fail("item needs a unit".into()))?;
                let idx = game
                    .find_unit(name)
                    .ok_or_else(|| fail(format!("no living unit `{name}`")))?;
                let u = &game.units[idx];
                if u.side != Side::Player || u.acted {
                    return Err(fail(format!("{name} cannot use an item now")));
                }
                if u.vulneraries <= 0 {
                    return Err(fail(format!("{name} has no vulneraries left")));
                }
                let heal = u.vulnerary_heal.min(u.max_hp - u.hp).max(0);
                game.units[idx].hp += heal;
                game.units[idx].vulneraries -= 1;
                game.units[idx].acted = true;
                log.push(format!(
                    "ITEM {name} uses a vulnerary: +{heal} HP (now {})",
                    game.units[idx].hp
                ));
            }
            "wait" => {
                let name = parts
                    .get(1)
                    .ok_or_else(|| fail("wait needs a unit".into()))?;
                let idx = game
                    .find_unit(name)
                    .ok_or_else(|| fail(format!("no living unit `{name}`")))?;
                game.units[idx].acted = true;
                log.push(format!("WAIT {name}"));
            }
            "end" => {
                enemy_phase(game, log);
                if !game.over {
                    game.turn += 1;
                    for u in game.units.iter_mut() {
                        u.acted = false;
                    }
                    let players: Vec<usize> = (0..game.units.len())
                        .filter(|&i| game.units[i].side == Side::Player)
                        .collect();
                    for i in players {
                        game.fort_heal(i, log);
                    }
                    log.push(format!("TURN {}", game.turn));
                }
            }
            "save" => {
                *save = Some(save_state(game));
                log.push("SAVE".to_string());
            }
            "load" => {
                let text = save
                    .clone()
                    .ok_or_else(|| fail("load before save".into()))?;
                load_state(game, &text).map_err(|e| fail(e))?;
                log.push("LOAD".to_string());
            }
            "assert-hp" => {
                let name = parts
                    .get(1)
                    .ok_or_else(|| fail("assert-hp needs a unit".into()))?;
                let want: i32 = parts
                    .get(2)
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| fail("assert-hp needs a value".into()))?;
                let idx = game
                    .units
                    .iter()
                    .position(|u| u.name.eq_ignore_ascii_case(name))
                    .ok_or_else(|| fail(format!("no unit `{name}`")))?;
                if game.units[idx].hp != want {
                    return Err(fail(format!(
                        "assert-hp {name}: want {want}, have {}",
                        game.units[idx].hp
                    )));
                }
            }
            "assert-pos" => {
                let name = parts
                    .get(1)
                    .ok_or_else(|| fail("assert-pos needs a unit".into()))?;
                let x: i32 = parts
                    .get(2)
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| fail("assert-pos needs x".into()))?;
                let y: i32 = parts
                    .get(3)
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| fail("assert-pos needs y".into()))?;
                let idx = game
                    .find_unit(name)
                    .ok_or_else(|| fail(format!("no living unit `{name}`")))?;
                if (game.units[idx].x, game.units[idx].y) != (x, y) {
                    return Err(fail(format!(
                        "assert-pos {name}: want ({x},{y}), have ({},{})",
                        game.units[idx].x, game.units[idx].y
                    )));
                }
            }
            "assert-chapter" => {
                let want: usize = parts
                    .get(1)
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| fail("assert-chapter needs a value".into()))?;
                if game.chapter_idx + 1 != want {
                    return Err(fail(format!(
                        "assert-chapter: want {want}, have {}",
                        game.chapter_idx + 1
                    )));
                }
            }
            "assert-turn" => {
                let want: i32 = parts
                    .get(1)
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| fail("assert-turn needs a value".into()))?;
                if game.turn != want {
                    return Err(fail(format!(
                        "assert-turn: want {want}, have {}",
                        game.turn
                    )));
                }
            }
            "assert-combats" => {
                let want: u32 = parts
                    .get(1)
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| fail("assert-combats needs a value".into()))?;
                if game.combats != want {
                    return Err(fail(format!(
                        "assert-combats: want {want}, have {}",
                        game.combats
                    )));
                }
            }
            "assert-alive" => {
                let name = parts
                    .get(1)
                    .ok_or_else(|| fail("assert-alive needs a unit".into()))?;
                if game.find_unit(name).is_none() {
                    return Err(fail(format!("assert-alive {name}: not alive")));
                }
            }
            "assert-dead" => {
                let name = parts
                    .get(1)
                    .ok_or_else(|| fail("assert-dead needs a unit".into()))?;
                if game.find_unit(name).is_some() {
                    return Err(fail(format!("assert-dead {name}: still alive")));
                }
            }
            "assert-clear" => {
                if !game.campaign_clear {
                    return Err(fail("assert-clear: campaign not clear".into()));
                }
            }
            other => return Err(fail(format!("unknown verb `{other}`"))),
        }
        if was_over && parts[0] != "status" && parts[0] != "map" && !parts[0].starts_with("assert")
        {
            // Commands issued after the campaign ended are refused;
            // the command that ended it, reads, and asserts are fine.
            return Err(fail("the campaign is over".into()));
        }
    }
    Ok(())
}
