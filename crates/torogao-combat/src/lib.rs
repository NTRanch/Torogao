//! torogao-combat — generalized combat/encounter mechanism families,
//! ported for torogao in its own language.
//!
//! Each module carries one mechanism family generalized from an
//! Adult Games Week source game (Phase-3 lane P3-5, origin_lane
//! agw-review-20261201). Everything here is a pure function or a
//! small deterministic state machine over plain data, following the
//! torogao-jam-laws pattern home: explicit contracts, bounded work,
//! no hidden behaviour, integer arithmetic wherever a value is
//! counted so twin runs agree bit for bit. No engine integration is
//! wired here; hosts call these modules from their encounter code.
//!
//! Content labels (Bloch §9): every family in this crate is
//! `nsfw`-labelled by origin EXCEPT `boss_loadout`, which is a
//! plainly SFW mechanism and is labelled `sfw` at its module.

#![forbid(unsafe_code)]

// ---------------------------------------------------------------------------
// F1 kill-currency gallery unlock — Escape Dungeon 2 [ADOPT]
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod kill_currency {
    use std::collections::BTreeMap;
    /// Data table: enemy type -> (currency id, drop amount, gallery cost).
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct KillCurrencyTable {
        pub drops: BTreeMap<String, (String, u64)>,
        pub gallery_cost: BTreeMap<String, u64>,
        pub unlock_all_loop_threshold: u64,
    }
    impl Default for KillCurrencyTable {
        fn default() -> Self {
            let mut drops = BTreeMap::new();
            drops.insert("wolf".to_string(), ("wolf_memory".to_string(), 1));
            drops.insert("mage".to_string(), ("mage_memory".to_string(), 1));
            let mut gallery_cost = BTreeMap::new();
            gallery_cost.insert("wolf".to_string(), 5);
            gallery_cost.insert("mage".to_string(), 8);
            Self { drops, gallery_cost, unlock_all_loop_threshold: 12 }
        }
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Ledger {
        pub currency: BTreeMap<String, u64>,
        pub unlocked: Vec<String>,
        pub loops: u64,
    }
    impl Ledger {
        /// A kill credits that enemy type's own scene-currency.
        pub fn record_kill(&mut self, t: &KillCurrencyTable, enemy_type: &str) -> bool {
            match t.drops.get(enemy_type) {
                Some((cur, amt)) => { *self.currency.entry(cur.clone()).or_insert(0) += amt; true }
                None => false,
            }
        }
        /// Winning is a collection route: spend the type's currency to
        /// unlock its gallery entry. Fails closed when short.
        pub fn unlock(&mut self, t: &KillCurrencyTable, enemy_type: &str) -> bool {
            let (cur, _) = match t.drops.get(enemy_type) { Some(v) => v, None => return false };
            let cost = t.gallery_cost.get(enemy_type).copied().unwrap_or(0);
            let bal = self.currency.get(cur).copied().unwrap_or(0);
            if bal < cost || self.unlocked.iter().any(|u| u == enemy_type) { return false; }
            self.currency.insert(cur.clone(), bal - cost);
            self.unlocked.push(enemy_type.to_string());
            true
        }
        /// Escape valve: at the loop threshold every gallery entry
        /// unlocks at no cost (endings are still earned separately).
        pub fn unlock_all_available(&self, t: &KillCurrencyTable) -> bool {
            self.loops >= t.unlock_all_loop_threshold
        }
        pub fn unlock_all(&mut self, t: &KillCurrencyTable) -> bool {
            if !self.unlock_all_available(t) { return false; }
            for k in t.drops.keys() {
                if !self.unlocked.iter().any(|u| u == k) { self.unlocked.push(k.clone()); }
            }
            true
        }
    }
}

// ---------------------------------------------------------------------------
// F2 incitement gauge — Succubus Successor [ADOPT]
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod incitement {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Outcome { Fighting, Converted }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Enemy { pub hp: i64, pub gauge: u64, pub threshold: u64 }
    /// One ordinary attack: deals damage AND fills the second meter.
    /// When the gauge reaches threshold the fight converts to a scene
    /// paying `sigil_payout` progression currency.
    pub fn attack(e: &mut Enemy, damage: i64, gauge_gain: u64) -> (Outcome, u64) {
        if e.gauge >= e.threshold { return (Outcome::Converted, 0); }
        e.hp -= damage;
        e.gauge += gauge_gain;
        if e.gauge >= e.threshold { (Outcome::Converted, 1) } else { (Outcome::Fighting, 0) }
    }
    pub const SIGIL_PAYOUT: u64 = 1;
    pub fn payout(converted: bool) -> u64 { if converted { SIGIL_PAYOUT } else { 0 } }
}

// ---------------------------------------------------------------------------
// F3 purification — Sin Spire [ADOPT]
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod purification {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum State { Alive, Pending { revive_at: u64 }, Purified, Revived }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Foe { pub state: State, pub revive_delay: u64, pub payout: u64 }
    pub fn defeat(f: &mut Foe, now: u64) {
        if f.state == State::Alive { f.state = State::Pending { revive_at: now + f.revive_delay }; }
    }
    /// Time passes: an unpurified pending foe revives and re-threatens.
    pub fn tick(f: &mut Foe, now: u64) {
        if let State::Pending { revive_at } = f.state {
            if now >= revive_at { f.state = State::Revived; }
        }
    }
    /// Convert a pending foe in-world: pays resources and counts as
    /// permanent progress. Returns payout, 0 if not pending.
    pub fn purify(f: &mut Foe, progress: &mut u64) -> u64 {
        if matches!(f.state, State::Pending { .. }) {
            f.state = State::Purified; *progress += 1; f.payout
        } else { 0 }
    }
}

// ---------------------------------------------------------------------------
// F4 tactics combat with dual resolution — Third Crisis
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod dual_resolution {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Route { Fight, Seduce }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Status { Open, WonByFight, WonBySeduce }
    /// One encounter framework; two resolution meters share it.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Encounter { pub hp: i64, pub resolve: i64, pub appeal: i64, pub appeal_threshold: i64, pub status: Status }
    impl Encounter {
        pub fn new(hp: i64, appeal_threshold: i64) -> Self {
            Self { hp, resolve: hp, appeal: 0, appeal_threshold, status: Status::Open }
        }
        pub fn act(&mut self, route: Route, amount: i64) -> Status {
            if self.status != Status::Open { return self.status; }
            match route {
                Route::Fight => { self.resolve -= amount; if self.resolve <= 0 { self.status = Status::WonByFight; } }
                Route::Seduce => { self.appeal += amount; if self.appeal >= self.appeal_threshold { self.status = Status::WonBySeduce; } }
            }
            self.status
        }
    }
}

// ---------------------------------------------------------------------------
// F5 stat-coupled combat formulas — Jerez's Arena III
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod stat_formulas {
    use std::collections::BTreeMap;
    /// Retunable formula table: formula name -> (stat, milli-coefficient)
    /// terms plus a base. Integer milli-math keeps evaluation exact.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct FormulaTable { pub formulas: BTreeMap<String, (i64, Vec<(String, i64)>)> }
    impl FormulaTable {
        pub fn set(&mut self, name: &str, base: i64, terms: Vec<(String, i64)>) {
            self.formulas.insert(name.to_string(), (base, terms));
        }
        /// Stats such as arousal / obedience are first-class inputs,
        /// named in the same table as strength or agility.
        pub fn eval(&self, name: &str, stats: &BTreeMap<String, i64>) -> Option<i64> {
            let (base, terms) = self.formulas.get(name)?;
            let mut acc = *base;
            for (stat, coeff_milli) in terms {
                acc += stats.get(stat).copied().unwrap_or(0) * coeff_milli / 1000;
            }
            Some(acc)
        }
    }
    pub fn default_table() -> FormulaTable {
        let mut t = FormulaTable::default();
        t.set("strike", 10, vec![("strength".into(), 1500), ("arousal".into(), 250)]);
        t.set("command", 5, vec![("obedience".into(), 1000), ("charisma".into(), 500)]);
        t
    }
}

// ---------------------------------------------------------------------------
// F6 timed parry window in turn-based card combat — AURA 2
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod timed_parry {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ParryWindow { pub opens_at: u64, pub closes_at: u64, pub combo_gain: u64 }
    /// A defensive input inside the window negates the attack and
    /// converts it into combo resource; outside it, nothing converts.
    pub fn parry(w: &ParryWindow, input_tick: u64, combo: &mut u64) -> bool {
        if input_tick >= w.opens_at && input_tick <= w.closes_at {
            *combo += w.combo_gain; true
        } else { false }
    }
}

// ---------------------------------------------------------------------------
// F7 mid-combo weapon-form transformation — Replica Rose Recall
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod weapon_form {
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Combo { pub form: String, pub chain: u64, pub expires_at: u64 }
    impl Combo {
        pub fn new(form: &str) -> Self { Self { form: form.to_string(), chain: 0, expires_at: 0 } }
        pub fn hit(&mut self, now: u64, window: u64) { self.chain += 1; self.expires_at = now + window; }
        /// Transform input inside an active combo swaps the moveset
        /// (form) WITHOUT resetting the chain to neutral. At neutral
        /// (chain expired) the swap is a plain equip and chain stays 0.
        pub fn transform(&mut self, new_form: &str, now: u64) -> bool {
            let active = self.chain > 0 && now <= self.expires_at;
            self.form = new_form.to_string();
            if !active { self.chain = 0; }
            active
        }
        pub fn moveset<'a>(&self, table: &'a std::collections::BTreeMap<String, Vec<String>>) -> &'a [String] {
            table.get(&self.form).map(|v| v.as_slice()).unwrap_or(&[])
        }
    }
}

// ---------------------------------------------------------------------------
// F8 versus-puzzle encounter resolution — Under Contract
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod versus_puzzle {
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Fighter { pub name: String, pub hp: i64, pub kit: Vec<String> }
    /// A dexterity match-3 duel resolves a boss encounter: each
    /// matched group of n>=3 deals (n-2)*per_gem damage. Campaign cast
    /// members are reused as versus fighters unchanged (same struct).
    pub fn resolve_move(attacker: &Fighter, defender: &mut Fighter, matches: &[u32], per_gem: i64) -> i64 {
        let _ = attacker;
        let mut dmg = 0i64;
        for &n in matches { if n >= 3 { dmg += (n as i64 - 2) * per_gem; } }
        defender.hp -= dmg;
        dmg
    }
    pub fn defeated(f: &Fighter) -> bool { f.hp <= 0 }
}

// ---------------------------------------------------------------------------
// F9 superweapon-charge defense mission — TurretGirls
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod superweapon_defense {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Mission { pub charge: u64, pub charge_max: u64, pub generators: u64, pub per_generator: u64, pub per_kill: u64 }
    impl Mission {
        pub fn tick(&mut self) { self.charge = (self.charge + self.generators * self.per_generator).min(self.charge_max); }
        pub fn record_kill(&mut self) { self.charge = (self.charge + self.per_kill).min(self.charge_max); }
        pub fn ready(&self) -> bool { self.charge >= self.charge_max }
        pub fn fire(&mut self) -> bool { if self.ready() { self.charge = 0; true } else { false } }
    }
}

// ---------------------------------------------------------------------------
// F10 merge-physics minigame module (host arm) — Horny Suika
// content_label: nsfw (boudoir catalogues the template separately)
// ---------------------------------------------------------------------------
pub mod merge_minigame {
    /// Tier table: index = tier, value = score. Overflow of the
    /// container is the fail state; score thresholds unlock rewards.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Board { pub capacity: usize, pub pieces: Vec<u32>, pub tiers: Vec<u64>, pub score: u64, pub overflowed: bool }
    impl Board {
        pub fn new(capacity: usize, tiers: Vec<u64>) -> Self { Self { capacity, pieces: Vec::new(), tiers, score: 0, overflowed: false } }
        pub fn drop_piece(&mut self, tier: u32) -> bool {
            if self.overflowed { return false; }
            self.pieces.push(tier);
            // Merge pass: two equal adjacent tiers become the next tier.
            loop {
                let mut merged = false;
                for i in 0..self.pieces.len().saturating_sub(1) {
                    if self.pieces[i] == self.pieces[i + 1] && (self.pieces[i] as usize + 1) < self.tiers.len() {
                        let t = self.pieces[i] + 1;
                        self.pieces[i] = t;
                        self.pieces.remove(i + 1);
                        self.score += self.tiers[t as usize];
                        merged = true; break;
                    }
                }
                if !merged { break; }
            }
            if self.pieces.len() > self.capacity { self.overflowed = true; }
            !self.overflowed
        }
        pub fn unlocked(&self, thresholds: &[u64]) -> Vec<bool> {
            thresholds.iter().map(|&t| self.score >= t).collect()
        }
    }
}

// ---------------------------------------------------------------------------
// F11 boss-power mix-and-match loadout — Future Fragments
// content_label: SFW — plainly SFW mechanism; lumen shared-core
// candidate (shared-core candidacy noted in the lane record; the
// lumen landing is a separate act under the independence rule —
// this crate is the torogao arm only).
// ---------------------------------------------------------------------------
pub mod boss_loadout {
    use std::collections::BTreeSet;
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Ability { pub id: String, pub source_boss: String, pub tags: BTreeSet<String> }
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Loadout { pub slots: usize, pub equipped: Vec<Ability> }
    impl Loadout {
        /// A defeated boss yields its ability into the collection;
        /// equipping is bounded by slots and combines tag sets into a
        /// player-built kit.
        pub fn equip(&mut self, a: Ability) -> bool {
            if self.equipped.len() >= self.slots || self.equipped.iter().any(|e| e.id == a.id) { return false; }
            self.equipped.push(a); true
        }
        pub fn kit_tags(&self) -> BTreeSet<String> {
            self.equipped.iter().flat_map(|a| a.tags.iter().cloned()).collect()
        }
        /// Traversal gates check the built kit, not a fixed ability set.
        pub fn passes_gate(&self, required: &BTreeSet<String>) -> bool {
            required.is_subset(&self.kit_tags())
        }
    }
}

// ---------------------------------------------------------------------------
// F12 shared-growth roster progression — M:Brace [ADOPT]
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod shared_growth {
    use std::collections::BTreeMap;
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Roster { pub own_level: BTreeMap<String, u64>, pub lead_set: Vec<String> }
    impl Roster {
        /// Invest in a lead-set member; the roster baseline is the
        /// minimum lead level, inherited by every member.
        pub fn invest(&mut self, member: &str, levels: u64) {
            *self.own_level.entry(member.to_string()).or_insert(0) += levels;
            if !self.lead_set.iter().any(|m| m == member) { self.lead_set.push(member.to_string()); }
        }
        pub fn baseline(&self) -> u64 {
            self.lead_set.iter().map(|m| self.own_level.get(m).copied().unwrap_or(0)).min().unwrap_or(0)
        }
        pub fn effective_level(&self, member: &str) -> u64 {
            self.own_level.get(member).copied().unwrap_or(0).max(self.baseline())
        }
    }
}

// ---------------------------------------------------------------------------
// F13 defeat-to-recruit — Glowstick Pirates
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod defeat_recruit {
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Unit { pub id: String, pub kit: Vec<String>, pub hp: i64 }
    /// Victory converts a SELECTED defeated enemy into a party member
    /// with its kit intact. Unselected or undefeated enemies do not join.
    pub fn recruit(defeated: &Unit, selected: bool, party: &mut Vec<Unit>) -> bool {
        if !selected || defeated.hp > 0 { return false; }
        party.push(Unit { id: defeated.id.clone(), kit: defeated.kit.clone(), hp: 1 });
        true
    }
}

// ---------------------------------------------------------------------------
// F14 dual-role roster family — Cloud Meadow / Love n War (both)
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod dual_role {
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Member {
        pub id: String, pub combat_power: u64, pub production_rate: u64,
        pub relationship: u64, pub upgrades: u64, pub tale_done: bool,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Role { Combat, Production, Partner }
    /// One roster/state record serves combat unit, production worker
    /// and relationship partner simultaneously — roles are views over
    /// the same member, never copies.
    pub fn role_value(m: &Member, role: Role) -> u64 {
        match role {
            Role::Combat => m.combat_power + m.upgrades * 2,
            Role::Production => m.production_rate + m.upgrades,
            Role::Partner => m.relationship,
        }
    }
    /// Companion-as-unit: unit upgrades are gated by route progress.
    pub fn try_upgrade(m: &mut Member, route_progress: u64, required: u64) -> bool {
        if route_progress < required { return false; }
        m.upgrades += 1; true
    }
    /// Recruitment-by-personal-tale: completing a character's tale
    /// feeds them into the defense roster.
    pub fn recruit_by_tale(m: &Member, defense_roster: &mut Vec<String>) -> bool {
        if !m.tale_done { return false; }
        defense_roster.push(m.id.clone()); true
    }
}

// ---------------------------------------------------------------------------
// F15 spectator-donation economy — Your God Damn Battle-Beast
// content_label: nsfw
// §3 provenance: source passed on the unambiguously-adult-setting
// limb (televised adult tournament cast; no explicit character-age
// line in the mature-content note) — batch-08 row 155.
// ---------------------------------------------------------------------------
pub mod spectator_donations {
    /// Between fights, an in-fiction livestream audience donates by
    /// performance tier: donations = base * tier multiplier + hype.
    pub fn donations(performance: u64, hype: u64) -> u64 {
        let mult = match performance { 0..=39 => 1, 40..=69 => 2, 70..=89 => 3, _ => 5 };
        10 * mult + hype
    }
    pub fn settle(meta_currency: &mut u64, performance: u64, hype: u64) -> u64 {
        let d = donations(performance, hype);
        *meta_currency += d; d
    }
}

// ---------------------------------------------------------------------------
// F16 transformation progression ladder — Carnal Instinct
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod transformation_ladder {
    /// Power growth visibly re-bodies the character: the current form
    /// tier IS the progression readout. Thresholds are data.
    pub fn form_tier(power: u64, thresholds: &[u64]) -> usize {
        thresholds.iter().filter(|&&t| power >= t).count()
    }
    pub fn form_name<'a>(power: u64, thresholds: &[u64], names: &'a [&'a str]) -> &'a str {
        let tier = form_tier(power, thresholds).min(names.len().saturating_sub(1));
        names.get(tier).copied().unwrap_or("")
    }
}

// ---------------------------------------------------------------------------
// F17 self-upgrading minigame board — Lure of Passion
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod self_upgrading_board {
    use std::collections::BTreeMap;
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Board { pub symbol_value: BTreeMap<String, u64>, pub materials: u64 }
    impl Board {
        /// A raid pays materials; materials permanently upgrade the
        /// raid's own match symbols (value += level cost curve).
        pub fn raid(&mut self, materials: u64, matches: &[(&str, u64)]) -> u64 {
            self.materials += materials;
            let mut score = 0;
            for (sym, n) in matches { score += self.symbol_value.get(*sym).copied().unwrap_or(1) * n; }
            score
        }
        pub fn upgrade_symbol(&mut self, symbol: &str, cost: u64, gain: u64) -> bool {
            if self.materials < cost { return false; }
            self.materials -= cost;
            *self.symbol_value.entry(symbol.to_string()).or_insert(1) += gain;
            true
        }
    }
}

// ---------------------------------------------------------------------------
// F18 roguelite one-verb build diversification — Demon Hand
// (That Time I Got Reincarnated as a Demon Hand)
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod one_verb_builds {
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Build { pub verb: String, pub split: u64, pub chain: u64, pub burn: u64, pub archetype: String }
    /// One verb, diversified by modifiers: total hits = 1 + split,
    /// each chaining `chain` extra times, plus burn ticks.
    pub fn verb_damage(b: &Build, base: i64) -> i64 {
        let hits = 1 + b.split;
        base * hits as i64 + base * b.chain as i64 + b.burn as i64
    }
    /// Build-archetype gating on the scene-reward loop: a reward is
    /// offered only when its required archetype matches the build.
    pub fn reward_offered(b: &Build, required_archetype: &str) -> bool {
        required_archetype.is_empty() || b.archetype == required_archetype
    }
}

// ---------------------------------------------------------------------------
// F19 NG+ collection carryover + deckbuilding expedition — Magic Academy
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod ngplus_deckbuilding {
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Collection { pub cards: Vec<String>, pub gallery_points: u64, pub relationship_points: u64 }
    /// NG+ carryover: a declared fraction (milli) of the collection
    /// carries into the new cycle; the rest is archived, not lost
    /// silently — the count is returned.
    pub fn carryover(c: &Collection, keep_milli: u64) -> (Vec<String>, usize) {
        let keep = c.cards.len() * keep_milli as usize / 1000;
        (c.cards.iter().take(keep).cloned().collect(), c.cards.len() - keep)
    }
    /// Deckbuilding expedition loop: drawing the expedition deck in
    /// order pays relationship/gallery points per card rarity tag.
    pub fn expedition(deck: &[String], c: &mut Collection) -> u64 {
        let mut gained = 0u64;
        for card in deck {
            let pts = if card.ends_with(":rare") { 5 } else { 1 };
            gained += pts;
            c.relationship_points += pts;
            c.gallery_points += pts / 2;
        }
        gained
    }
}

#[cfg(test)]
mod tests;
