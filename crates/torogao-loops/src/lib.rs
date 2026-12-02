//! torogao-loops — generalized loop mechanism families, ported for
//! torogao in its own language.
//!
//! Each module carries one mechanism family generalized from an
//! Adult Games Week source game (Phase-3 lane P3-8 top-up,
//! origin_lane agw-review-20261201). Everything here is a pure
//! function or a small deterministic state machine over plain data,
//! following the torogao-combat / torogao-jam-laws pattern home:
//! explicit contracts, bounded work, no hidden behaviour, integer
//! arithmetic wherever a value is counted so twin runs agree bit
//! for bit. No engine integration is wired here; hosts call these
//! modules from their game code.
//!
//! Content labels (Bloch §9): every family in this crate is
//! `nsfw`-labelled by origin. Family 1 carries a recorded SFW arm:
//! its mechanism is framing-independent (see its module).

#![forbid(unsafe_code)]

// ---------------------------------------------------------------------------
// F1 scarcity-funded session loop — BUNNY GARDEN 2 [ADAPT]
// content_label: nsfw (mechanism framing-independent; SFW arm below)
//
// An earn-phase economy whose ONLY sink is a time-boxed social
// venue. Earn-phase income comes from jobs and from liquidating
// your own possessions (each possession sells exactly once). The
// venue is open only on declared venue days; spending anywhere
// else does not exist in this machine. Inside the venue, an
// intoxication level accumulates from ordered items, and at a
// data-driven threshold the variant table swaps in alternate
// performance/dialogue variants for the base ids.
//
// SFW ARM (modification of record): the mechanism is
// framing-independent. An SFW hosting drops the alcohol framing —
// `intoxication` becomes any named state (fatigue, stage-fright,
// sugar rush, mana charge…) whose level swaps variant sets. Only
// the table labels change; the state machine is identical.
// ---------------------------------------------------------------------------
pub mod session_loop {
    use std::collections::BTreeMap;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Phase {
        Earn,
        Venue,
    }

    /// Data tables for one hosting of the loop.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct LoopTable {
        /// job id -> pay
        pub jobs: BTreeMap<String, i64>,
        /// possession id -> one-time resale value
        pub possessions: BTreeMap<String, i64>,
        /// venue item id -> (price, intoxication gain)
        pub venue_items: BTreeMap<String, (i64, u64)>,
        /// base variant id -> alternate variant id
        pub variant_swaps: BTreeMap<String, String>,
        /// intoxication level at/above which variants swap
        pub swap_threshold: u64,
        /// minutes a single venue session may last
        pub session_budget_minutes: u64,
        /// weekday indices (0..7) on which the venue is open
        pub venue_weekdays: Vec<u64>,
    }

    impl Default for LoopTable {
        fn default() -> Self {
            let mut jobs = BTreeMap::new();
            jobs.insert("shift".to_string(), 40);
            jobs.insert("gig".to_string(), 25);
            let mut possessions = BTreeMap::new();
            possessions.insert("chair".to_string(), 15);
            possessions.insert("console".to_string(), 60);
            let mut venue_items = BTreeMap::new();
            venue_items.insert("soda".to_string(), (10, 0));
            venue_items.insert("house_pour".to_string(), (20, 1));
            let mut variant_swaps = BTreeMap::new();
            variant_swaps.insert("song_a".to_string(), "song_a_tipsy".to_string());
            variant_swaps.insert("chat_a".to_string(), "chat_a_tipsy".to_string());
            Self {
                jobs,
                possessions,
                venue_items,
                variant_swaps,
                swap_threshold: 2,
                session_budget_minutes: 120,
                venue_weekdays: vec![5, 6],
            }
        }
    }

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Loop {
        pub cash: i64,
        pub liquidated: Vec<String>,
        pub phase: Phase,
        pub weekday: u64,
        pub intoxication: u64,
        pub session_minutes: u64,
        pub affection: BTreeMap<String, i64>,
    }

    impl Default for Phase {
        fn default() -> Self {
            Phase::Earn
        }
    }

    impl Loop {
        pub fn new() -> Self {
            Self::default()
        }

        /// Earn phase only: work a known job. Unknown jobs pay
        /// nothing and change nothing (fail-closed).
        pub fn work(&mut self, t: &LoopTable, job: &str) -> bool {
            if self.phase != Phase::Earn {
                return false;
            }
            match t.jobs.get(job) {
                Some(pay) => {
                    self.cash += pay;
                    true
                }
                None => false,
            }
        }

        /// Earn phase only: liquidate one of your own possessions.
        /// Each possession sells exactly once; an unknown or
        /// already-sold possession converts to nothing.
        pub fn liquidate(&mut self, t: &LoopTable, possession: &str) -> bool {
            if self.phase != Phase::Earn {
                return false;
            }
            if self.liquidated.iter().any(|p| p == possession) {
                return false;
            }
            match t.possessions.get(possession) {
                Some(value) => {
                    self.cash += value;
                    self.liquidated.push(possession.to_string());
                    true
                }
                None => false,
            }
        }

        pub fn venue_open(&self, t: &LoopTable) -> bool {
            t.venue_weekdays.contains(&self.weekday)
        }

        /// The venue is the only sink, and only on venue days.
        /// Entering starts a fresh time-boxed session.
        pub fn enter_venue(&mut self, t: &LoopTable) -> bool {
            if self.phase != Phase::Earn || !self.venue_open(t) {
                return false;
            }
            self.phase = Phase::Venue;
            self.session_minutes = 0;
            self.intoxication = 0;
            true
        }

        /// Venue phase only: order an item. This is the sole way
        /// cash leaves the economy. Fails closed when the item is
        /// unknown, the session has expired, or cash is short —
        /// in every failure case nothing is spent and no
        /// intoxication or affection is gained.
        pub fn order(&mut self, t: &LoopTable, item: &str, host: &str) -> bool {
            if self.phase != Phase::Venue {
                return false;
            }
            if self.session_minutes >= t.session_budget_minutes {
                return false;
            }
            let (price, gain) = match t.venue_items.get(item) {
                Some(v) => *v,
                None => return false,
            };
            if self.cash < price {
                return false;
            }
            self.cash -= price;
            self.intoxication += gain;
            *self.affection.entry(host.to_string()).or_insert(0) += 1;
            true
        }

        /// Advance the session clock. At the budget the session
        /// is over: the loop returns to the earn phase and the
        /// variant-swapping state resets.
        pub fn advance_minutes(&mut self, t: &LoopTable, minutes: u64) -> bool {
            if self.phase != Phase::Venue {
                return false;
            }
            self.session_minutes += minutes;
            if self.session_minutes >= t.session_budget_minutes {
                self.phase = Phase::Earn;
                self.intoxication = 0;
                self.session_minutes = 0;
            }
            true
        }

        /// Leave the venue voluntarily; same reset as expiry.
        pub fn leave_venue(&mut self) -> bool {
            if self.phase != Phase::Venue {
                return false;
            }
            self.phase = Phase::Earn;
            self.intoxication = 0;
            self.session_minutes = 0;
            true
        }

        /// Advance to the next weekday (earn phase only).
        pub fn next_day(&mut self) -> bool {
            if self.phase != Phase::Earn {
                return false;
            }
            self.weekday = (self.weekday + 1) % 7;
            true
        }

        /// The variant swap: below the threshold the base variant
        /// serves; at/above it the alternate serves when the table
        /// declares one, else the base still serves.
        pub fn variant_for(&self, t: &LoopTable, base: &str) -> String {
            if self.intoxication >= t.swap_threshold {
                if let Some(alt) = t.variant_swaps.get(base) {
                    return alt.clone();
                }
            }
            base.to_string()
        }
    }
}

// ---------------------------------------------------------------------------
// F2 job-minigame-yields-evidence loop — Sex, Secrets & Used Tech [ADOPT]
// content_label: nsfw
//
// A mundane service job is the information faucet: completing a
// job pays its wage and, for story jobs, recovers a piece of the
// customer's data as evidence. Evidence is a spendable narrative
// currency with exactly three dispositions — keep, trade, expose —
// each with declared relationship consequences, and each evidence
// item can be spent exactly once. Transfers as-is as a
// quest-economy pattern.
// ---------------------------------------------------------------------------
pub mod evidence_loop {
    use std::collections::BTreeMap;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Disposition {
        Keep,
        Trade,
        Expose,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Job {
        pub wage: i64,
        pub stamina_cost: u64,
        /// evidence id recovered by this job, if any
        pub evidence: Option<String>,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct EvidenceSpec {
        /// character the data concerns
        pub subject: String,
        pub trade_price: i64,
        /// relationship deltas per disposition, applied to subject
        pub keep_delta: i64,
        pub trade_delta: i64,
        pub expose_delta: i64,
        /// reputation gained on expose
        pub expose_reputation: i64,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct EvidenceTable {
        pub jobs: BTreeMap<String, Job>,
        pub evidence: BTreeMap<String, EvidenceSpec>,
    }

    impl Default for EvidenceTable {
        fn default() -> Self {
            let mut jobs = BTreeMap::new();
            jobs.insert(
                "screen_swap".to_string(),
                Job {
                    wage: 30,
                    stamina_cost: 2,
                    evidence: None,
                },
            );
            jobs.insert(
                "data_recovery".to_string(),
                Job {
                    wage: 45,
                    stamina_cost: 3,
                    evidence: Some("ledger_photos".to_string()),
                },
            );
            let mut evidence = BTreeMap::new();
            evidence.insert(
                "ledger_photos".to_string(),
                EvidenceSpec {
                    subject: "client_a".to_string(),
                    trade_price: 80,
                    keep_delta: 2,
                    trade_delta: -1,
                    expose_delta: -5,
                    expose_reputation: 3,
                },
            );
            Self { jobs, evidence }
        }
    }

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Shop {
        pub cash: i64,
        pub stamina: u64,
        pub reputation: i64,
        /// evidence ids currently held, unspent
        pub held: Vec<String>,
        /// evidence ids already spent (any disposition)
        pub spent: Vec<String>,
        pub relationships: BTreeMap<String, i64>,
    }

    impl Shop {
        pub fn new(stamina: u64) -> Self {
            Self {
                stamina,
                ..Self::default()
            }
        }

        /// Work a job: pays the wage and recovers its evidence.
        /// Fails closed — no wage, no evidence — when the job is
        /// unknown or stamina is short.
        pub fn complete_job(&mut self, t: &EvidenceTable, job: &str) -> bool {
            let spec = match t.jobs.get(job) {
                Some(j) => j.clone(),
                None => return false,
            };
            if self.stamina < spec.stamina_cost {
                return false;
            }
            self.stamina -= spec.stamina_cost;
            self.cash += spec.wage;
            if let Some(ev) = &spec.evidence {
                if !self.held.contains(ev) && !self.spent.contains(ev) {
                    self.held.push(ev.clone());
                }
            }
            true
        }

        /// Spend one held evidence item exactly once, under one
        /// disposition. An item that is not held — never recovered,
        /// or already spent — converts to nothing: no cash, no
        /// reputation, no relationship change.
        pub fn spend_evidence(
            &mut self,
            t: &EvidenceTable,
            evidence: &str,
            disposition: Disposition,
        ) -> bool {
            if !self.held.iter().any(|e| e == evidence) {
                return false;
            }
            let spec = match t.evidence.get(evidence) {
                Some(s) => s.clone(),
                None => return false,
            };
            self.held.retain(|e| e != evidence);
            self.spent.push(evidence.to_string());
            let delta = match disposition {
                Disposition::Keep => spec.keep_delta,
                Disposition::Trade => {
                    self.cash += spec.trade_price;
                    spec.trade_delta
                }
                Disposition::Expose => {
                    self.reputation += spec.expose_reputation;
                    spec.expose_delta
                }
            };
            *self.relationships.entry(spec.subject.clone()).or_insert(0) += delta;
            true
        }
    }
}

// ---------------------------------------------------------------------------
// F3 alternating dual-protagonist day/night structure — Double Trouble [ADAPT]
// content_label: nsfw
//
// Two leads with complementary abilities who can never coexist:
// exactly one is active, determined by the day/night phase. All
// planning is forced through the swap boundary — inventory and
// clues are shared, abilities are not. The swap moment itself is
// a designed reward: a joint action, requiring one ability from
// each lead, is legal ONLY in the transition window opened by a
// swap, and the window closes on the next ordinary action. A hard
// day deadline bounds the whole structure, fail-closed.
// ---------------------------------------------------------------------------
pub mod dual_protagonist {
    use std::collections::BTreeMap;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub enum Lead {
        Day,
        Night,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Phase {
        Day,
        Night,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct DualTable {
        /// lead -> ability ids only that lead holds
        pub abilities: BTreeMap<Lead, Vec<String>>,
        /// joint action id -> (day-lead ability, night-lead ability, reward clue)
        pub joint_actions: BTreeMap<String, (String, String, String)>,
        /// hard deadline in days; the case closes when it passes
        pub deadline_days: u64,
    }

    impl Default for DualTable {
        fn default() -> Self {
            let mut abilities = BTreeMap::new();
            abilities.insert(Lead::Day, vec!["interview".to_string(), "tail".to_string()]);
            abilities.insert(
                Lead::Night,
                vec!["lockpick".to_string(), "eavesdrop".to_string()],
            );
            let mut joint_actions = BTreeMap::new();
            joint_actions.insert(
                "twilight_interrogation".to_string(),
                (
                    "interview".to_string(),
                    "eavesdrop".to_string(),
                    "confession".to_string(),
                ),
            );
            Self {
                abilities,
                joint_actions,
                deadline_days: 30,
            }
        }
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Dual {
        pub phase: Phase,
        /// 1-based day counter
        pub day: u64,
        /// true only in the window opened by a swap
        pub in_transition: bool,
        /// shared across the swap boundary by design
        pub clues: Vec<String>,
        pub inventory: Vec<String>,
    }

    impl Default for Dual {
        fn default() -> Self {
            Self {
                phase: Phase::Day,
                day: 1,
                in_transition: false,
                clues: Vec::new(),
                inventory: Vec::new(),
            }
        }
    }

    impl Dual {
        pub fn new() -> Self {
            Self::default()
        }

        /// Exactly one lead is ever active; the phase decides.
        pub fn active_lead(&self) -> Lead {
            match self.phase {
                Phase::Day => Lead::Day,
                Phase::Night => Lead::Night,
            }
        }

        pub fn expired(&self, t: &DualTable) -> bool {
            self.day > t.deadline_days
        }

        /// An ability serves only while its own lead is active.
        /// The other lead's abilities never serve — the two can
        /// never coexist, so there is no combined turn.
        pub fn can_use(&self, t: &DualTable, ability: &str) -> bool {
            if self.expired(t) {
                return false;
            }
            t.abilities
                .get(&self.active_lead())
                .map(|set| set.iter().any(|a| a == ability))
                .unwrap_or(false)
        }

        /// Use an active-lead ability to gain a clue. Any ordinary
        /// action closes the transition window. Fails closed for
        /// the inactive lead's abilities and after the deadline.
        pub fn act(&mut self, t: &DualTable, ability: &str, clue: &str) -> bool {
            if !self.can_use(t, ability) {
                return false;
            }
            self.in_transition = false;
            if !self.clues.iter().any(|c| c == clue) {
                self.clues.push(clue.to_string());
            }
            true
        }

        /// The swap: day -> night same day, night -> next day.
        /// Opens the transition window. After the deadline the
        /// structure is closed and no swap occurs.
        pub fn swap(&mut self, t: &DualTable) -> bool {
            if self.expired(t) {
                return false;
            }
            self.phase = match self.phase {
                Phase::Day => Phase::Night,
                Phase::Night => {
                    self.day += 1;
                    Phase::Day
                }
            };
            self.in_transition = true;
            true
        }

        /// A transition-moment joint action: legal ONLY inside
        /// the swap window, and only when the declared action's
        /// ability pair matches one ability from each lead.
        /// Mid-phase it converts to nothing. On success it pays
        /// its reward clue and closes the window.
        pub fn joint_action(&mut self, t: &DualTable, action: &str) -> bool {
            if !self.in_transition || self.expired(t) {
                return false;
            }
            let (day_ab, night_ab, reward) = match t.joint_actions.get(action) {
                Some(v) => v.clone(),
                None => return false,
            };
            let day_ok = t
                .abilities
                .get(&Lead::Day)
                .map(|set| set.iter().any(|a| a == &day_ab))
                .unwrap_or(false);
            let night_ok = t
                .abilities
                .get(&Lead::Night)
                .map(|set| set.iter().any(|a| a == &night_ab))
                .unwrap_or(false);
            if !day_ok || !night_ok {
                return false;
            }
            self.in_transition = false;
            if !self.clues.iter().any(|c| c == &reward) {
                self.clues.push(reward);
            }
            true
        }
    }
}

#[cfg(test)]
mod tests;
