//! torogao-struct — generalized narrative-structure, time and
//! economy mechanism families, ported for torogao in its own
//! language.
//!
//! Each module carries one mechanism family generalized from an
//! Adult Games Week source game (Phase-3 lane P3-7, origin_lane
//! agw-review-20261201). Everything here is a pure function or a
//! small deterministic state machine over plain data, following
//! the torogao-jam-laws / torogao-combat pattern home: explicit
//! contracts, bounded work, no hidden behaviour, integer
//! arithmetic wherever a value is counted so twin runs agree bit
//! for bit. No engine integration is wired here; hosts call these
//! modules from their narrative / management code. Families that
//! would need engine surgery in the game interpreter
//! (`torogao-author::game`) land here as spec+data modules with
//! the integration held — see the lane record.
//!
//! Content labels (Bloch §9): every family in this crate is
//! `nsfw`-labelled by origin EXCEPT `sports_match`, which is a
//! plainly SFW mechanism and is labelled `sfw` at its module
//! (reusable by lumen, torogao's SFW sibling).

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

// ---------------------------------------------------------------------------
// S1 dual-mode presentation layer — The Lust City 2 [ADOPT];
//    also Lust Academy Season 1
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod dual_mode {
    use super::{BTreeMap, BTreeSet};
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Mode {
        Linear,
        FreeRoam,
    }
    /// One authored content graph. `next` is the linear chain;
    /// `requires` gates free-roam entry. The SAME graph serves
    /// both modes — the mode is a traversal rule, not content.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Graph {
        pub nodes: Vec<String>,
        pub next: BTreeMap<String, String>,
        pub requires: BTreeMap<String, Vec<String>>,
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Traversal {
        pub mode: Mode,
        pub visited: Vec<String>,
        pub current: Option<String>,
    }
    impl Default for Mode {
        fn default() -> Self {
            Mode::Linear
        }
    }
    impl Traversal {
        pub fn enter(&mut self, g: &Graph, node: &str) -> bool {
            if !g.nodes.iter().any(|n| n == node) {
                return false;
            }
            match self.mode {
                Mode::Linear => {
                    let ok = match &self.current {
                        None => {
                            g.next.values().all(|v| v != node)
                                || g.nodes.first().map(|f| f == node).unwrap_or(false)
                        }
                        Some(cur) => g.next.get(cur).map(|n| n == node).unwrap_or(false),
                    };
                    if !ok {
                        return false;
                    }
                }
                Mode::FreeRoam => {
                    let req = g.requires.get(node).cloned().unwrap_or_default();
                    if !req.iter().all(|r| self.visited.iter().any(|v| v == r)) {
                        return false;
                    }
                }
            }
            self.current = Some(node.to_string());
            if !self.visited.iter().any(|v| v == node) {
                self.visited.push(node.to_string());
            }
            true
        }
        /// Mode switch is engine-level: visited state is kept,
        /// only the traversal rule changes.
        pub fn switch_mode(&mut self, mode: Mode) {
            self.mode = mode;
        }
        pub fn visited_set(&self) -> BTreeSet<String> {
            self.visited.iter().cloned().collect()
        }
    }
}

// ---------------------------------------------------------------------------
// S2 sequel continuity — The Queen of Phalli Book II;
//    playable recap-as-state-reconstruction — College Kings 2
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod sequel {
    use super::BTreeMap;
    /// The player DECLARES the previous volume's route; the
    /// sequel seeds state from the declaration alone. No save
    /// file of the prior volume is read (no format coupling).
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Declaration {
        pub route: String,
        pub choices: BTreeMap<String, String>,
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct SeedTable {
        pub routes: BTreeMap<String, BTreeMap<String, i64>>,
    }
    pub fn seed_from_declaration(t: &SeedTable, d: &Declaration) -> Option<BTreeMap<String, i64>> {
        let mut state = t.routes.get(&d.route)?.clone();
        for (k, v) in &d.choices {
            state.insert(format!("declared:{k}"), v.len() as i64);
        }
        Some(state)
    }
    /// Recap onboarding: the player replays short reconstruction
    /// prompts; each answer writes the state key it rebuilds.
    /// A recap is complete only when every required key was
    /// reconstructed — fail-closed, no silent defaults.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Recap {
        pub required: Vec<String>,
        pub rebuilt: BTreeMap<String, i64>,
    }
    impl Recap {
        pub fn answer(&mut self, key: &str, value: i64) -> bool {
            if !self.required.iter().any(|k| k == key) {
                return false;
            }
            self.rebuilt.insert(key.to_string(), value);
            true
        }
        pub fn complete(&self) -> bool {
            self.required.iter().all(|k| self.rebuilt.contains_key(k))
        }
        pub fn into_state(self) -> Option<BTreeMap<String, i64>> {
            if self.complete() {
                Some(self.rebuilt)
            } else {
                None
            }
        }
    }
}

// ---------------------------------------------------------------------------
// S3 delayed-consequence visitor ledger — Witch Potions
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod visitor_ledger {
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Record {
        pub visitor: String,
        pub interaction: String,
        pub fire_at_branch: String,
        pub effect: String,
        pub fired: bool,
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Ledger {
        pub records: Vec<Record>,
    }
    impl Ledger {
        /// Every interaction writes a deferred record; nothing
        /// fires at write time.
        pub fn record(
            &mut self,
            visitor: &str,
            interaction: &str,
            fire_at_branch: &str,
            effect: &str,
        ) {
            self.records.push(Record {
                visitor: visitor.into(),
                interaction: interaction.into(),
                fire_at_branch: fire_at_branch.into(),
                effect: effect.into(),
                fired: false,
            });
        }
        /// Entering a branch fires exactly its due records, once.
        pub fn enter_branch(&mut self, branch: &str) -> Vec<String> {
            let mut out = Vec::new();
            for r in &mut self.records {
                if !r.fired && r.fire_at_branch == branch {
                    r.fired = true;
                    out.push(r.effect.clone());
                }
            }
            out
        }
        pub fn pending(&self) -> usize {
            self.records.iter().filter(|r| !r.fired).count()
        }
    }
}

// ---------------------------------------------------------------------------
// S4 abstinence route as a first-class path — Projekt Melody
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod abstinence {
    use super::BTreeSet;
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct RouteGraph {
        pub nodes: Vec<String>,
        pub intimacy_nodes: BTreeSet<String>,
        /// Every route graph MUST name its own abstinence ending.
        pub abstinence_ending: Option<String>,
        pub endings: Vec<String>,
    }
    /// Validation: a graph without a declared abstinence ending
    /// is rejected — the path is first-class, not an accident.
    pub fn validate(g: &RouteGraph) -> Result<(), &'static str> {
        match &g.abstinence_ending {
            None => Err("missing_abstinence_ending"),
            Some(e) if !g.endings.iter().any(|x| x == e) => Err("abstinence_ending_not_in_endings"),
            _ => Ok(()),
        }
    }
    /// Resolve a playthrough: visiting no intimacy node yields
    /// the abstinence ending state, distinct from all others.
    pub fn resolve(g: &RouteGraph, visited: &[String]) -> Option<String> {
        if visited.iter().any(|v| g.intimacy_nodes.contains(v)) {
            return None;
        }
        g.abstinence_ending.clone()
    }
}

// ---------------------------------------------------------------------------
// S5 puzzle-gated investigation — The Genesis Order;
//    admission-gate deduction — Not a Succubus;
//    clue-through-intimacy case board — Guilty Pleasures;
//    hidden-identity checklist + fail-forward — Please, Come Inside
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod investigation {
    use super::{BTreeMap, BTreeSet};
    /// A deduction lock: the next relationship beat unlocks by
    /// SOLVING (presenting the required clue set), not by a
    /// dialogue choice.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct DeductionLock {
        pub beat: String,
        pub required_clues: BTreeSet<String>,
        pub unlocked: bool,
    }
    impl DeductionLock {
        pub fn solve(&mut self, presented: &BTreeSet<String>) -> bool {
            if self.required_clues.iter().all(|c| presented.contains(c)) {
                self.unlocked = true;
            }
            self.unlocked
        }
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Admission {
        Admit,
        Refuse,
        Undecided,
    }
    /// inspect -> gather -> admit/refuse loop: a decision is
    /// only legal after inspection AND evidence gathering.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct AdmissionGate {
        pub inspected: bool,
        pub gathered: BTreeSet<String>,
        pub decision: Option<Admission>,
    }
    impl AdmissionGate {
        pub fn inspect(&mut self) {
            self.inspected = true;
        }
        pub fn gather(&mut self, evidence: &str) -> bool {
            if !self.inspected {
                return false;
            }
            self.gathered.insert(evidence.into());
            true
        }
        pub fn decide(&mut self, d: Admission) -> bool {
            if !self.inspected || self.gathered.is_empty() {
                return false;
            }
            self.decision = Some(d);
            true
        }
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum EvidenceSource {
        Observation,
        Document,
        IntimacyScene,
        Testimony,
    }
    /// Case board: scenes — including relationship scenes typed
    /// as evidence sources — feed clues onto one board.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct CaseBoard {
        pub clues: BTreeMap<String, EvidenceSource>,
        pub pins: Vec<(String, String)>,
    }
    impl CaseBoard {
        pub fn add_clue(&mut self, clue: &str, source: EvidenceSource) {
            self.clues.insert(clue.into(), source);
        }
        pub fn pin(&mut self, clue: &str, suspect: &str) -> bool {
            if !self.clues.contains_key(clue) {
                return false;
            }
            self.pins.push((clue.into(), suspect.into()));
            true
        }
        pub fn clue_set(&self) -> BTreeSet<String> {
            self.clues.keys().cloned().collect()
        }
    }
    /// Hidden-identity inspection against a checklist. Failing
    /// still unlocks the fail-forward scene — fail-forward,
    /// never fail-dead.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct IdentityChecklist {
        pub items: Vec<String>,
        pub pass_threshold: usize,
        pub fail_forward_scene: String,
        pub pass_scene: String,
    }
    pub fn check_identity(c: &IdentityChecklist, observed: &BTreeSet<String>) -> String {
        let hits = c.items.iter().filter(|i| observed.contains(*i)).count();
        if hits >= c.pass_threshold {
            c.pass_scene.clone()
        } else {
            c.fail_forward_scene.clone()
        }
    }
}

// ---------------------------------------------------------------------------
// S6 explorable-3D-hub VN structure — Leap Into Life
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod hub {
    use super::BTreeSet;
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Hub {
        pub zones: Vec<String>,
        pub links: Vec<(String, String)>,
        pub collectibles: Vec<(String, String)>, // (zone, item)
        pub puzzle_in_zone: Vec<(String, String)>, // (zone, puzzle)
        pub scene_gate: Vec<(String, usize, String)>, // (puzzle, collectibles needed, scene)
        pub collected: BTreeSet<String>,
        pub solved: BTreeSet<String>,
        pub current: Option<String>,
    }
    impl Hub {
        pub fn move_to(&mut self, zone: &str) -> bool {
            let ok = match &self.current {
                None => self.zones.first().map(|z| z == zone).unwrap_or(false),
                Some(cur) => self
                    .links
                    .iter()
                    .any(|(a, b)| (a == cur && b == zone) || (b == cur && a == zone)),
            };
            if ok {
                self.current = Some(zone.into());
            }
            ok
        }
        pub fn collect_here(&mut self) -> Vec<String> {
            let cur = match &self.current {
                Some(c) => c.clone(),
                None => return Vec::new(),
            };
            let mut got = Vec::new();
            for (z, item) in &self.collectibles {
                if *z == cur && self.collected.insert(item.clone()) {
                    got.push(item.clone());
                }
            }
            got
        }
        pub fn solve_here(&mut self, puzzle: &str) -> bool {
            let cur = match &self.current {
                Some(c) => c.clone(),
                None => return false,
            };
            if self
                .puzzle_in_zone
                .iter()
                .any(|(z, p)| *z == cur && p == puzzle)
            {
                self.solved.insert(puzzle.into());
                true
            } else {
                false
            }
        }
        /// Cinematic scenes are connective tissue's payoff: a
        /// scene unlocks when its puzzle is solved AND its
        /// collectible count is met.
        pub fn unlocked_scenes(&self) -> Vec<String> {
            self.scene_gate
                .iter()
                .filter(|(p, need, _)| self.solved.contains(p) && self.collected.len() >= *need)
                .map(|(_, _, s)| s.clone())
                .collect()
        }
    }
}

// ---------------------------------------------------------------------------
// S7 time-loop knowledge-keyed hints — Lust Theory
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod time_loop {
    use super::BTreeSet;
    /// Knowledge flags are EXPLICIT save state: they survive a
    /// loop reset by design, everything else does not.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct LoopState {
        pub knowledge: BTreeSet<String>,
        pub loop_count: u64,
        pub transient_flags: BTreeSet<String>,
    }
    impl LoopState {
        pub fn learn(&mut self, fact: &str) {
            self.knowledge.insert(fact.into());
        }
        pub fn reset_loop(&mut self) {
            self.loop_count += 1;
            self.transient_flags.clear();
        }
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct HintTable {
        pub tiers: Vec<(String, String, String)>,
    } // (puzzle, required knowledge, hint)
    /// A hint is served only when the loop-acquired knowledge
    /// it is keyed to is carried in the save state.
    pub fn hint_for(t: &HintTable, s: &LoopState, puzzle: &str) -> Option<String> {
        t.tiers
            .iter()
            .find(|(p, k, _)| p == puzzle && s.knowledge.contains(k))
            .map(|(_, _, h)| h.clone())
    }
}

// ---------------------------------------------------------------------------
// S8 dossier / codex-gallery unified record — Eden Protocol
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod dossier {
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct CharacterRecord {
        pub id: String,
        pub biography: String,
        pub combat_stats: Vec<(String, i64)>,
        pub scene_unlock_index: Vec<String>,
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Dossier {
        pub records: Vec<CharacterRecord>,
    }
    impl Dossier {
        pub fn get(&self, id: &str) -> Option<&CharacterRecord> {
            self.records.iter().find(|r| r.id == id)
        }
        /// One record unifies all three facets; a record missing
        /// any facet is incomplete, never silently partial.
        pub fn complete(rec: &CharacterRecord) -> bool {
            !rec.biography.is_empty()
                && !rec.combat_stats.is_empty()
                && !rec.scene_unlock_index.is_empty()
        }
        pub fn unlock_scene(&mut self, id: &str, scene: &str) -> bool {
            match self.records.iter_mut().find(|r| r.id == id) {
                Some(r) => {
                    if !r.scene_unlock_index.iter().any(|s| s == scene) {
                        r.scene_unlock_index.push(scene.into());
                    }
                    true
                }
                None => false,
            }
        }
    }
}

// ---------------------------------------------------------------------------
// S9 character-pack content architecture — Kemopop!
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod character_pack {
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct PackManifest {
        pub id: String,
        pub character: String,
        pub stages: Vec<String>,
        pub art_refs: Vec<String>,
        pub rules: Vec<(String, i64)>,
        /// Estate intake law: a user-imported pack carries an
        /// age attestation and per-pack content labels, or it
        /// does not import. Fail-closed.
        pub age_attested: bool,
        pub content_labels: Vec<String>,
    }
    pub fn validate_pack(p: &PackManifest) -> Result<(), &'static str> {
        if p.id.is_empty() || p.character.is_empty() {
            return Err("missing_identity");
        }
        if p.stages.is_empty() {
            return Err("no_stages");
        }
        if !p.age_attested {
            return Err("missing_age_attestation");
        }
        if p.content_labels.is_empty() {
            return Err("missing_content_labels");
        }
        Ok(())
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct PackRegistry {
        pub packs: Vec<PackManifest>,
    }
    impl PackRegistry {
        pub fn import(&mut self, p: PackManifest) -> Result<(), &'static str> {
            validate_pack(&p)?;
            if self.packs.iter().any(|x| x.id == p.id) {
                return Err("duplicate_pack");
            }
            self.packs.push(p);
            Ok(())
        }
    }
}

// ---------------------------------------------------------------------------
// S10 epistolary relationship channel — Everlusting Life
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod epistolary {
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Letter {
        pub from: String,
        pub to: String,
        pub affection_delta: i64,
        pub read: bool,
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Channel {
        pub letters: Vec<Letter>,
        pub affection: i64,
    }
    impl Channel {
        /// The bond system between battles is letter exchange.
        pub fn send(&mut self, from: &str, to: &str, affection_delta: i64) {
            self.letters.push(Letter {
                from: from.into(),
                to: to.into(),
                affection_delta,
                read: false,
            });
        }
        pub fn read_all(&mut self, reader: &str) -> i64 {
            let mut gained = 0;
            for l in &mut self.letters {
                if l.to == reader && !l.read {
                    l.read = true;
                    gained += l.affection_delta;
                }
            }
            self.affection += gained;
            gained
        }
        /// Affection converts to a passive combat bonus:
        /// +1 per full 10 affection, capped at +5.
        pub fn passive_bonus(&self) -> i64 {
            (self.affection / 10).clamp(0, 5)
        }
    }
}

// ---------------------------------------------------------------------------
// S11 time-pressure family
// content_label: nsfw (per sub-family source, below)
// ---------------------------------------------------------------------------
pub mod time_pressure {
    /// Recurring-obligation ledger — Rich & Youn: dated upkeep
    /// deadlines tick against a zero-balance VN.
    pub mod obligations {
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct Obligation {
            pub id: String,
            pub due_day: u64,
            pub amount: i64,
            pub period_days: u64,
            pub paid: bool,
        }
        #[derive(Clone, Debug, Default, PartialEq, Eq)]
        pub struct Ledger {
            pub items: Vec<Obligation>,
            pub balance: i64,
        }
        impl Ledger {
            pub fn pay(&mut self, id: &str) -> bool {
                let idx = match self.items.iter().position(|o| o.id == id && !o.paid) {
                    Some(i) => i,
                    None => return false,
                };
                if self.balance < self.items[idx].amount {
                    return false;
                }
                self.balance -= self.items[idx].amount;
                // Recurring: paying closes this cycle and the
                // obligation reopens at its next dated deadline.
                self.items[idx].due_day += self.items[idx].period_days;
                true
            }
            pub fn overdue(&self, day: u64) -> Vec<String> {
                self.items
                    .iter()
                    .filter(|o| !o.paid && o.due_day < day)
                    .map(|o| o.id.clone())
                    .collect()
            }
        }
    }
    /// Fixed-weekday debt deadline, dual-currency settlement —
    /// Ice Cream. Weekday: 0=Mon..6=Sun; deadline weekday fixed.
    pub mod debt {
        pub fn weekday_of(day: u64) -> u64 {
            day % 7
        }
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct Debt {
            pub due_weekday: u64,
            pub cash_due: i64,
            pub token_due: i64,
        }
        /// Settlement needs BOTH currencies; partial fails closed.
        pub fn settle(d: &Debt, day: u64, cash: &mut i64, tokens: &mut i64) -> bool {
            if weekday_of(day) != d.due_weekday {
                return false;
            }
            if *cash < d.cash_due || *tokens < d.token_due {
                return false;
            }
            *cash -= d.cash_due;
            *tokens -= d.token_due;
            true
        }
        pub fn missed(d: &Debt, day: u64) -> bool {
            weekday_of(day) == d.due_weekday
        }
    }
    /// Deadline-prep scheduler — Operation Gang Bank: a hard
    /// day-count budget, competing prep spends, and the finale
    /// resolves from accumulated prep only.
    pub mod deadline_prep {
        use super::super::BTreeMap;
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct Prep {
            pub days_left: u64,
            pub spent: BTreeMap<String, u64>,
        }
        impl Prep {
            pub fn spend(&mut self, track: &str, days: u64) -> bool {
                if days > self.days_left {
                    return false;
                }
                self.days_left -= days;
                *self.spent.entry(track.into()).or_insert(0) += days;
                true
            }
            pub fn finale_score(&self, weights: &BTreeMap<String, i64>) -> i64 {
                self.spent
                    .iter()
                    .map(|(k, v)| weights.get(k).copied().unwrap_or(0) * (*v as i64))
                    .sum()
            }
        }
    }
    /// Monthly directive loop — Cao Cao's Ambition: a fixed
    /// action-point budget split across management / training /
    /// relationships moves shared stats.
    pub mod directive {
        use super::super::BTreeMap;
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Category {
            Management,
            Training,
            Relationships,
        }
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct Month {
            pub ap_left: u64,
            pub stats: BTreeMap<String, i64>,
        }
        pub fn run_month(
            ap: u64,
            plan: &[(Category, u64, String, i64)],
        ) -> Option<BTreeMap<String, i64>> {
            let total: u64 = plan.iter().map(|(_, n, _, _)| *n).sum();
            if total > ap {
                return None;
            }
            let mut stats = BTreeMap::new();
            for (_, n, stat, per) in plan {
                *stats.entry(stat.clone()).or_insert(0) += (*n as i64) * per;
            }
            Some(stats)
        }
    }
    /// Day-prep / night-payoff two-phase loop — How to Train
    /// Your Spirit: prep bought by day pays out at night, then
    /// the slate clears.
    pub mod two_phase {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Phase {
            Day,
            Night,
        }
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct Loop {
            pub phase: Phase,
            pub prep: i64,
            pub payoff_total: i64,
        }
        impl Loop {
            pub fn prep(&mut self, amount: i64) -> bool {
                if self.phase != Phase::Day {
                    return false;
                }
                self.prep += amount;
                true
            }
            pub fn nightfall(&mut self, multiplier: i64) -> i64 {
                if self.phase != Phase::Day {
                    return 0;
                }
                let payoff = self.prep * multiplier;
                self.payoff_total += payoff;
                self.prep = 0;
                self.phase = Phase::Night;
                payoff
            }
            pub fn dawn(&mut self) {
                self.phase = Phase::Day;
            }
        }
    }
    /// Time-boxed spatial-hierarchy progression — SPITE:
    /// exactly one in-game month; building tiers are gates.
    pub mod month_box {
        pub const MONTH_DAYS: u64 = 30;
        pub fn tier_unlocked(day: u64, tier: u64, days_per_tier: u64) -> bool {
            day < MONTH_DAYS && day >= tier * days_per_tier
        }
        pub fn month_over(day: u64) -> bool {
            day >= MONTH_DAYS
        }
    }
    /// Weekly rotating event nights with expiring event
    /// currency — Desire Empire: currency from last week's
    /// event does not survive the rotation.
    pub mod rotating_nights {
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct Rotation {
            pub week: u64,
            pub event_currency: i64,
            pub lifetime_earned: i64,
        }
        impl Rotation {
            pub fn earn(&mut self, n: i64) {
                self.event_currency += n;
                self.lifetime_earned += n;
            }
            pub fn rotate(&mut self) -> i64 {
                let expired = self.event_currency;
                self.event_currency = 0;
                self.week += 1;
                expired
            }
        }
    }
}

// ---------------------------------------------------------------------------
// S12 management family
// content_label: nsfw (per sub-family source, below; sports_match sfw)
// ---------------------------------------------------------------------------
pub mod management {
    /// Stacking-department base build — Sinful Gods: duplicate
    /// departments are a legitimate strategy; rooms feed mission
    /// abilities + ambient events + a stress meter, weekly cadence.
    pub mod dept_base {
        use super::super::BTreeMap;
        #[derive(Clone, Debug, Default, PartialEq, Eq)]
        pub struct Base {
            pub rooms: Vec<String>,
            pub stress: i64,
        }
        impl Base {
            pub fn build(&mut self, dept: &str) {
                self.rooms.push(dept.into());
                self.stress += 2;
            }
            pub fn counts(&self) -> BTreeMap<String, u64> {
                let mut m = BTreeMap::new();
                for r in &self.rooms {
                    *m.entry(r.clone()).or_insert(0) += 1;
                }
                m
            }
            /// Ability strength scales with the stack count.
            pub fn ability_power(&self, dept: &str, per_room: i64) -> i64 {
                self.counts().get(dept).copied().unwrap_or(0) as i64 * per_room
            }
            /// Weekly tick: ambient events add stress; rest rooms vent it.
            pub fn weekly_tick(&mut self, ambient_stress: i64, vent_per_rest_room: i64) {
                let vents = self.counts().get("rest").copied().unwrap_or(0) as i64;
                self.stress = (self.stress + ambient_stress - vents * vent_per_rest_room).max(0);
            }
        }
    }
    /// Training-shaped per-unit skill trees coupled to a trade
    /// economy — Slaves of Rome: single-player, internal market
    /// (price moves with the player's own trades only).
    pub mod skill_trade {
        use super::super::{BTreeMap, BTreeSet};
        #[derive(Clone, Debug, Default, PartialEq, Eq)]
        pub struct SkillTree {
            pub nodes: BTreeMap<String, Vec<String>>,
            pub learned: BTreeSet<String>,
        }
        impl SkillTree {
            pub fn learn(&mut self, node: &str) -> bool {
                let reqs = match self.nodes.get(node) {
                    Some(r) => r.clone(),
                    None => return false,
                };
                if !reqs.iter().all(|r| self.learned.contains(r)) {
                    return false;
                }
                self.learned.insert(node.into());
                true
            }
        }
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct Market {
            pub base_price: i64,
            pub net_bought: i64,
        }
        impl Market {
            pub fn price(&self) -> i64 {
                (self.base_price + self.net_bought).max(1)
            }
            pub fn buy(&mut self, n: i64) -> i64 {
                let cost = self.price() * n;
                self.net_bought += n;
                cost
            }
            pub fn sell(&mut self, n: i64) -> i64 {
                let proceeds = self.price() * n;
                self.net_bought -= n;
                proceeds
            }
        }
    }
    /// Heroine career-project arcs — One Iced Latte: external,
    /// measurable projects fed by management resources.
    pub mod career_project {
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct Project {
            pub id: String,
            pub progress: i64,
            pub milestones: Vec<i64>,
            pub reached: usize,
        }
        impl Project {
            pub fn feed(&mut self, resource: i64) -> Vec<i64> {
                self.progress += resource;
                let mut hit = Vec::new();
                while self.reached < self.milestones.len()
                    && self.progress >= self.milestones[self.reached]
                {
                    hit.push(self.milestones[self.reached]);
                    self.reached += 1;
                }
                hit
            }
            pub fn complete(&self) -> bool {
                self.reached == self.milestones.len()
            }
        }
    }
    /// Appearance-and-personality co-derivation — Deluded: both
    /// facets derive deterministically from lifestyle inputs;
    /// neither is authored independently.
    pub mod lifestyle {
        #[derive(Clone, Debug, Default, PartialEq, Eq)]
        pub struct Lifestyle {
            pub sleep: i64,
            pub exercise: i64,
            pub social: i64,
            pub study: i64,
        }
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct Derived {
            pub appearance: i64,
            pub personality: Vec<(String, i64)>,
        }
        pub fn derive(l: &Lifestyle) -> Derived {
            let appearance = l.sleep + 2 * l.exercise - l.study.max(0) / 2;
            let mut personality = vec![
                ("energy".to_string(), l.sleep + l.exercise),
                ("warmth".to_string(), l.social * 2 - l.study.max(0) / 3),
                ("focus".to_string(), l.study - l.social.max(0) / 2),
            ];
            personality.sort();
            Derived {
                appearance,
                personality,
            }
        }
    }
    /// Sports-match engine — Academy Love Saga: Tennis Angels EX.
    /// content_label: sfw — a plainly SFW mechanism: training-
    /// driven growth feeds a deterministic match core whose
    /// outcomes unlock story scenes. Reusable by lumen.
    pub mod sports_match {
        #[derive(Clone, Debug, Default, PartialEq, Eq)]
        pub struct Athlete {
            pub power: i64,
            pub technique: i64,
            pub stamina: i64,
        }
        impl Athlete {
            pub fn train(&mut self, stat: &str, sessions: i64) {
                match stat {
                    "power" => self.power += sessions,
                    "technique" => self.technique += sessions,
                    _ => self.stamina += sessions,
                }
            }
            pub fn rating(&self) -> i64 {
                self.power + self.technique + self.stamina
            }
        }
        /// Deterministic set score: higher rating wins sets;
        /// margin decides the set count. No RNG — twin-run safe.
        pub fn play_match(a: &Athlete, b: &Athlete) -> (u64, u64) {
            let diff = a.rating() - b.rating();
            if diff > 10 {
                (3, 0)
            } else if diff > 0 {
                (3, 1)
            } else if diff == 0 {
                (3, 2)
            } else if diff > -10 {
                (1, 3)
            } else {
                (0, 3)
            }
        }
        pub fn story_scene_unlocked(a: &Athlete, b: &Athlete, win_scene: &str) -> Option<String> {
            let (wa, _) = play_match(a, b);
            if wa == 3 {
                Some(win_scene.into())
            } else {
                None
            }
        }
    }
}

#[cfg(test)]
mod tests;
