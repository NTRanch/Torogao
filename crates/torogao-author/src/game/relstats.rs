//! Relationship/stat mechanism cluster (AGW Phase-3 lane
//! P3-4, origin_lane `agw-review-20261201`, content_label
//! `nsfw`): fourteen generalized, game-agnostic,
//! data-driven relationship/stat families, adopted from the
//! Adult Games Week census picks and re-expressed in this
//! crate's game-layer conventions — integer values only,
//! `BTreeMap` state (serialization order is key order), and
//! total, saturating evaluation: no float, no wall clock, no
//! panic. State is a pure function of (definitions, event
//! log), so a twin run over the same events is byte-equal.
//!
//! The families, each a definition record plus pure
//! operations over [`RelState`]:
//!
//! 1. [`OpposedPairDef`] — dual opposed meters (affection /
//!    fear) routing to different scene families (Desert
//!    Stalker).
//! 2. [`TriPoleDef`] — one sliding three-pole archetype
//!    trait read by later scenes (College Kings).
//! 3. [`TraitMatrixDef`] — per-character opposed weights on
//!    shared trait axes (My Ex-future Family).
//! 4. [`RouteAxisDef`] — per-character route axis (love vs
//!    corruption) selecting scene sets and endings (The
//!    Spellbook).
//! 5. [`PersonaDef`] — choices write protagonist traits;
//!    later NPC reactions are a weighted read of them
//!    (Price for Freedom).
//! 6. [`DiscoveryDef`] — hidden-desire / preference
//!    discovery map: experimentation reveals cells, a
//!    completed region unlocks branches (Soulgasm; Waifu
//!    Train).
//! 7. [`AccumulatorDef`] — hidden cumulative deception /
//!    obsession accumulator: concealed per-character state
//!    fed by player dishonesty; thresholds rewrite
//!    behaviour and endings. The raw value is never
//!    exposed — only the crossed tier is (My Cuckqueen
//!    Girlfriend) [ADOPT].
//! 8. [`ReputationDef`] — district-scoped reputation
//!    vector: reputation per location-district, never
//!    global (Witch Bitch).
//! 9. [`FactionDef`] — house/faction points competition
//!    gating group scenes and endings (Lust Academy
//!    Season 2).
//! 10. [`PressureDef`] — ambient-pressure stat: an
//!     environmental source raises a meter every tick; the
//!     player manages it; the meter gates world
//!     interactions (Third Crisis: Neon Nights).
//! 11. [`CycleDef`] — per-character fertility-cycle state
//!     machine: phase + desire + protection decide the
//!     outcome, data-driven per character (PerfectLover).
//! 12. [`PhoneDef`] — diegetic phone surface: an in-fiction
//!     feed as the relationship-stat surface, plus a phone
//!     -app hub for gallery/replay (Law School; Jock
//!     Studio).
//! 13. [`LoadoutDef`] — inventory-as-dialogue-loadout:
//!     equipped items determine conversation-battle
//!     options and outcomes (Love n Life: Happy Student)
//!     [ADOPT].
//! 14. [`RoutineDef`] — scheduled-routine NPC world:
//!     characters are findable only where/when their
//!     routine puts them, further gated by per-character
//!     stat combinations (Shattered Minds).
//!
//! Definitions are authored data (ids and integer
//! parameters); nothing here names a source game's content.

use std::collections::{BTreeMap, BTreeSet};

fn clamp(v: i64, lo: i64, hi: i64) -> i64 {
    v.clamp(lo, hi)
}

// ---- 1. opposed pair ----------------------------------------------

/// Family 1 definition: two opposed meters and the scene
/// family each routes to when it dominates by `margin`.
#[derive(Clone, Debug, PartialEq)]
pub struct OpposedPairDef {
    /// Definition id.
    pub id: String,
    /// Positive-pole meter name (e.g. affection).
    pub positive: String,
    /// Negative-pole meter name (e.g. fear).
    pub negative: String,
    /// Meter bound (values clamp to `[-bound, bound]`).
    pub bound: i64,
    /// Dominance margin: a pole routes only when it leads
    /// the other by at least this much.
    pub margin: i64,
    /// Scene family routed to when the positive pole leads.
    pub positive_family: String,
    /// Scene family routed to when the negative pole leads.
    pub negative_family: String,
    /// Scene family routed to when neither pole leads.
    pub neutral_family: String,
}

// ---- 2. tri-pole archetype ----------------------------------------

/// Family 2 definition: one sliding trait in
/// `[-bound, bound]`; the negative end, the centre band and
/// the positive end are three named archetype poles.
#[derive(Clone, Debug, PartialEq)]
pub struct TriPoleDef {
    /// Definition id.
    pub id: String,
    /// Trait bound.
    pub bound: i64,
    /// Half-width of the centre band.
    pub centre_band: i64,
    /// Archetype label below the centre band.
    pub low_pole: String,
    /// Archetype label inside the centre band.
    pub mid_pole: String,
    /// Archetype label above the centre band.
    pub high_pole: String,
}

// ---- 3. opposed-trait preference matrix ---------------------------

/// Family 3 definition: shared trait axes; each character
/// carries an opposed weight per axis (positive = drawn
/// to the axis's high end, negative = to its low end).
#[derive(Clone, Debug, PartialEq)]
pub struct TraitMatrixDef {
    /// Definition id.
    pub id: String,
    /// Shared axis ids, sorted.
    pub axes: Vec<String>,
    /// Per-character weights: character -> axis -> weight
    /// in `[-100, 100]`.
    pub weights: BTreeMap<String, BTreeMap<String, i64>>,
}

// ---- 4. route axis -------------------------------------------------

/// Family 4 definition: a per-character route axis; the
/// axis value selects a scene set, and at or beyond
/// `ending_threshold` selects the axis's ending.
#[derive(Clone, Debug, PartialEq)]
pub struct RouteAxisDef {
    /// Definition id.
    pub id: String,
    /// Low-end route name (e.g. love).
    pub low_route: String,
    /// High-end route name (e.g. corruption).
    pub high_route: String,
    /// Axis bound (values clamp to `[-bound, bound]`).
    pub bound: i64,
    /// `|value|` at or beyond which an ending is selected.
    pub ending_threshold: i64,
    /// Scene set id for the low route.
    pub low_scenes: String,
    /// Scene set id for the high route.
    pub high_scenes: String,
    /// Scene set id while undecided.
    pub undecided_scenes: String,
}

// ---- 5. protagonist persona ----------------------------------------

/// Family 5 definition: protagonist traits written by
/// choices, and per-NPC reaction rules read over them.
#[derive(Clone, Debug, PartialEq)]
pub struct PersonaDef {
    /// Definition id.
    pub id: String,
    /// Trait ids, sorted.
    pub traits: Vec<String>,
    /// Trait bound.
    pub bound: i64,
    /// Per-NPC reaction: npc -> (weights per trait,
    /// threshold, reaction id when met, reaction id when
    /// not met).
    pub reactions: BTreeMap<String, (BTreeMap<String, i64>, i64, String, String)>,
}

// ---- 6. discovery map ----------------------------------------------

/// Family 6 definition: per-character discovery regions;
/// each region holds named cells (a desire, a preference,
/// a sensitivity). Revealing every cell of a region
/// unlocks the region's branch.
#[derive(Clone, Debug, PartialEq)]
pub struct DiscoveryDef {
    /// Definition id.
    pub id: String,
    /// Region id -> cell ids, sorted.
    pub regions: BTreeMap<String, Vec<String>>,
    /// Region id -> branch id unlocked on completion.
    pub unlocks: BTreeMap<String, String>,
}

// ---- 7. hidden accumulator -----------------------------------------

/// Family 7 definition: a concealed per-character
/// accumulator fed by dishonesty events. Only the crossed
/// behaviour tier is ever visible; the raw value has no
/// accessor.
#[derive(Clone, Debug, PartialEq)]
pub struct AccumulatorDef {
    /// Definition id.
    pub id: String,
    /// Ascending (threshold, behaviour tier id) pairs.
    pub tiers: Vec<(i64, String)>,
    /// Ending id selected at the top tier, if authored.
    pub top_ending: Option<String>,
}

// ---- 8. district reputation ----------------------------------------

/// Family 8 definition: reputation is a vector over
/// districts; there is deliberately no global accessor.
#[derive(Clone, Debug, PartialEq)]
pub struct ReputationDef {
    /// Definition id.
    pub id: String,
    /// District ids, sorted.
    pub districts: Vec<String>,
    /// Reputation bound per district.
    pub bound: i64,
}

// ---- 9. faction competition ----------------------------------------

/// Family 9 definition: factions earn points; the leader
/// (ties broken by faction id order, deterministically)
/// gates group scenes and, at `ending_threshold`, the
/// ending.
#[derive(Clone, Debug, PartialEq)]
pub struct FactionDef {
    /// Definition id.
    pub id: String,
    /// Faction ids, sorted.
    pub factions: Vec<String>,
    /// Points at which the leader's ending is selected.
    pub ending_threshold: i64,
    /// Group scene id gated on having a sole leader.
    pub group_scene: String,
}

// ---- 10. ambient pressure ------------------------------------------

/// Family 10 definition: an environmental source adds
/// `rate_per_tick` every tick; authored relief events
/// subtract; at or above `gate_threshold` the named world
/// interactions are refused.
#[derive(Clone, Debug, PartialEq)]
pub struct PressureDef {
    /// Definition id.
    pub id: String,
    /// Meter ceiling.
    pub ceiling: i64,
    /// Per-tick ambient gain.
    pub rate_per_tick: i64,
    /// Value at or above which interactions gate.
    pub gate_threshold: i64,
    /// Interaction ids gated by the meter, sorted.
    pub gated_interactions: Vec<String>,
}

// ---- 11. fertility cycle -------------------------------------------

/// The phases of family 11's cycle state machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CyclePhase {
    /// Early, low-fertility phase.
    Resting,
    /// Rising phase.
    Rising,
    /// Peak-fertility phase.
    Peak,
    /// Late phase.
    Fading,
}

/// Family 11 definition: a per-character cycle. Phase is a
/// pure function of day-in-cycle; the outcome combines
/// phase, the character's desire value and whether
/// protection was used.
#[derive(Clone, Debug, PartialEq)]
pub struct CycleDef {
    /// Definition id.
    pub id: String,
    /// Cycle length in days (>= 4).
    pub cycle_days: i64,
    /// Last day (1-based, inclusive) of the Resting phase.
    pub resting_until: i64,
    /// Last day of the Rising phase.
    pub rising_until: i64,
    /// Last day of the Peak phase (later days are Fading).
    pub peak_until: i64,
    /// Desire (0..100) at or above which an unprotected
    /// Peak encounter yields the conceived outcome.
    pub desire_threshold: i64,
}

/// Family 11 outcome.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CycleOutcome {
    /// Protection was used: no conception regardless.
    Protected,
    /// Peak phase, desire met, unprotected.
    Conceived,
    /// Any other combination.
    NotConceived,
}

// ---- 12. diegetic phone --------------------------------------------

/// One feed entry on family 12's phone surface.
#[derive(Clone, Debug, PartialEq)]
pub struct FeedEntry {
    /// Tick the entry was posted.
    pub tick: u64,
    /// Character the entry reports on.
    pub character: String,
    /// The relationship-stat key the entry surfaces.
    pub stat: String,
    /// The stat's new value (the feed is the stat surface:
    /// what the player sees is what the state holds).
    pub value: i64,
}

/// Family 12 definition: the phone hub's apps. `feed` is
/// always present; gallery/replay are ordinary app ids.
#[derive(Clone, Debug, PartialEq)]
pub struct PhoneDef {
    /// Definition id.
    pub id: String,
    /// App ids on the hub, sorted (e.g. feed, gallery,
    /// replay, messages).
    pub apps: Vec<String>,
}

// ---- 13. dialogue loadout ------------------------------------------

/// Family 13 definition: items grant dialogue moves; a
/// conversation battle resolves from the equipped set.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadoutDef {
    /// Definition id.
    pub id: String,
    /// Item id -> dialogue move ids it grants.
    pub item_moves: BTreeMap<String, Vec<String>>,
    /// Move id -> power.
    pub move_power: BTreeMap<String, i64>,
    /// Opponent strength the loadout's total power must
    /// meet to win the conversation battle.
    pub win_threshold: i64,
}

// ---- 14. routine world ---------------------------------------------

/// One routine stop: at (weekday, slot) the character is
/// in `district`.
#[derive(Clone, Debug, PartialEq)]
pub struct RoutineStop {
    /// Weekday (0..6).
    pub weekday: i64,
    /// Slot index within the day.
    pub slot: u32,
    /// District id.
    pub district: String,
}

/// Family 14 definition: per-character routines plus a
/// stat-combination gate (all listed stat minimums must
/// hold for the encounter to be available).
#[derive(Clone, Debug, PartialEq)]
pub struct RoutineDef {
    /// Definition id.
    pub id: String,
    /// Character -> routine stops.
    pub routines: BTreeMap<String, Vec<RoutineStop>>,
    /// Character -> (stat id -> minimum value) combination
    /// gate.
    pub stat_gates: BTreeMap<String, BTreeMap<String, i64>>,
}

// ---- definitions & state -------------------------------------------

/// All fourteen families' definitions, authored as data.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RelDefs {
    /// Family 1 definitions by id.
    pub opposed_pairs: BTreeMap<String, OpposedPairDef>,
    /// Family 2 definitions by id.
    pub tri_poles: BTreeMap<String, TriPoleDef>,
    /// Family 3 definitions by id.
    pub trait_matrices: BTreeMap<String, TraitMatrixDef>,
    /// Family 4 definitions by id.
    pub route_axes: BTreeMap<String, RouteAxisDef>,
    /// Family 5 definition (one protagonist).
    pub persona: Option<PersonaDef>,
    /// Family 6 definitions by id.
    pub discovery: BTreeMap<String, DiscoveryDef>,
    /// Family 7 definitions by id.
    pub accumulators: BTreeMap<String, AccumulatorDef>,
    /// Family 8 definitions by id.
    pub reputations: BTreeMap<String, ReputationDef>,
    /// Family 9 definitions by id.
    pub factions: BTreeMap<String, FactionDef>,
    /// Family 10 definitions by id.
    pub pressures: BTreeMap<String, PressureDef>,
    /// Family 11 definitions by id.
    pub cycles: BTreeMap<String, CycleDef>,
    /// Family 12 definition (one phone).
    pub phone: Option<PhoneDef>,
    /// Family 13 definitions by id.
    pub loadouts: BTreeMap<String, LoadoutDef>,
    /// Family 14 definitions by id.
    pub routines: BTreeMap<String, RoutineDef>,
}

/// Runtime state for the whole cluster. Every map is a
/// `BTreeMap`, so equality and any serialization are
/// order-determined.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RelState {
    /// Ticks elapsed (drives family 10 and the feed clock).
    pub tick: u64,
    /// Family 1: def id -> character -> (positive, negative).
    pub pair_values: BTreeMap<String, BTreeMap<String, (i64, i64)>>,
    /// Family 2: def id -> value.
    pub tri_values: BTreeMap<String, i64>,
    /// Family 3: character -> axis -> observed trait value.
    pub trait_values: BTreeMap<String, BTreeMap<String, i64>>,
    /// Family 4: def id -> character -> axis value.
    pub route_values: BTreeMap<String, BTreeMap<String, i64>>,
    /// Family 5: trait id -> value.
    pub persona_values: BTreeMap<String, i64>,
    /// Family 6: def id -> character -> revealed cells.
    pub revealed: BTreeMap<String, BTreeMap<String, BTreeSet<String>>>,
    /// Family 7: def id -> character -> concealed value.
    /// Private by convention of this module: no public
    /// accessor returns it (see `accumulator_tier`).
    pub accumulator_values: BTreeMap<String, BTreeMap<String, i64>>,
    /// Family 8: def id -> district -> reputation.
    pub reputation_values: BTreeMap<String, BTreeMap<String, i64>>,
    /// Family 9: def id -> faction -> points.
    pub faction_points: BTreeMap<String, BTreeMap<String, i64>>,
    /// Family 10: def id -> meter value.
    pub pressure_values: BTreeMap<String, i64>,
    /// Family 11: def id -> character -> cycle start day.
    pub cycle_starts: BTreeMap<String, BTreeMap<String, i64>>,
    /// Family 12: the feed, in posting order.
    pub feed: Vec<FeedEntry>,
    /// Family 13: character -> equipped item ids.
    pub equipped: BTreeMap<String, BTreeSet<String>>,
    /// Plain per-character stats read by family 14's
    /// combination gates (stat id -> value).
    pub char_stats: BTreeMap<String, BTreeMap<String, i64>>,
}

impl RelState {
    /// Family 1: apply a delta to one pole of a pair.
    pub fn pair_apply(&mut self, defs: &RelDefs, def: &str, character: &str, positive: bool, delta: i64) {
        let Some(d) = defs.opposed_pairs.get(def) else { return };
        let e = self.pair_values.entry(def.into()).or_default().entry(character.into()).or_insert((0, 0));
        if positive { e.0 = clamp(e.0.saturating_add(delta), -d.bound, d.bound); }
        else { e.1 = clamp(e.1.saturating_add(delta), -d.bound, d.bound); }
    }

    /// Family 1: the scene family the pair routes to now.
    pub fn pair_route(&self, defs: &RelDefs, def: &str, character: &str) -> Option<String> {
        let d = defs.opposed_pairs.get(def)?;
        let (p, n) = self.pair_values.get(def).and_then(|m| m.get(character)).copied().unwrap_or((0, 0));
        if p - n >= d.margin { Some(d.positive_family.clone()) }
        else if n - p >= d.margin { Some(d.negative_family.clone()) }
        else { Some(d.neutral_family.clone()) }
    }

    /// Family 2: slide the archetype trait.
    pub fn tri_slide(&mut self, defs: &RelDefs, def: &str, delta: i64) {
        let Some(d) = defs.tri_poles.get(def) else { return };
        let e = self.tri_values.entry(def.into()).or_insert(0);
        *e = clamp(e.saturating_add(delta), -d.bound, d.bound);
    }

    /// Family 2: the archetype pole the trait reads as.
    pub fn tri_pole(&self, defs: &RelDefs, def: &str) -> Option<String> {
        let d = defs.tri_poles.get(def)?;
        let v = self.tri_values.get(def).copied().unwrap_or(0);
        if v < -d.centre_band { Some(d.low_pole.clone()) }
        else if v > d.centre_band { Some(d.high_pole.clone()) }
        else { Some(d.mid_pole.clone()) }
    }

    /// Family 3: set an observed trait value for a character.
    pub fn trait_set(&mut self, character: &str, axis: &str, value: i64) {
        self.trait_values.entry(character.into()).or_default().insert(axis.into(), clamp(value, -100, 100));
    }

    /// Family 3: preference score — the dot product of the
    /// character's opposed weights with observed values,
    /// in milliunits (divided by 100, truncating toward
    /// zero, deterministically).
    pub fn trait_score(&self, defs: &RelDefs, def: &str, character: &str) -> i64 {
        let Some(d) = defs.trait_matrices.get(def) else { return 0 };
        let Some(w) = d.weights.get(character) else { return 0 };
        let obs = self.trait_values.get(character);
        let mut sum: i64 = 0;
        for (axis, weight) in w {
            let v = obs.and_then(|m| m.get(axis)).copied().unwrap_or(0);
            sum = sum.saturating_add(weight.saturating_mul(v));
        }
        sum / 100
    }

    /// Family 4: move a character's route axis.
    pub fn route_apply(&mut self, defs: &RelDefs, def: &str, character: &str, delta: i64) {
        let Some(d) = defs.route_axes.get(def) else { return };
        let e = self.route_values.entry(def.into()).or_default().entry(character.into()).or_insert(0);
        *e = clamp(e.saturating_add(delta), -d.bound, d.bound);
    }

    /// Family 4: (scene set, ending) selected by the axis.
    pub fn route_selection(&self, defs: &RelDefs, def: &str, character: &str) -> Option<(String, Option<String>)> {
        let d = defs.route_axes.get(def)?;
        let v = self.route_values.get(def).and_then(|m| m.get(character)).copied().unwrap_or(0);
        if v >= d.ending_threshold { Some((d.high_scenes.clone(), Some(d.high_route.clone()))) }
        else if v <= -d.ending_threshold { Some((d.low_scenes.clone(), Some(d.low_route.clone()))) }
        else if v > 0 { Some((d.high_scenes.clone(), None)) }
        else if v < 0 { Some((d.low_scenes.clone(), None)) }
        else { Some((d.undecided_scenes.clone(), None)) }
    }

    /// Family 5: a choice writes protagonist traits.
    pub fn persona_write(&mut self, defs: &RelDefs, writes: &BTreeMap<String, i64>) {
        let Some(d) = &defs.persona else { return };
        for (t, delta) in writes {
            if !d.traits.contains(t) { continue; }
            let e = self.persona_values.entry(t.clone()).or_insert(0);
            *e = clamp(e.saturating_add(*delta), -d.bound, d.bound);
        }
    }

    /// Family 5: an NPC's reaction to the shaped persona.
    pub fn persona_reaction(&self, defs: &RelDefs, npc: &str) -> Option<String> {
        let d = defs.persona.as_ref()?;
        let (w, threshold, met, unmet) = d.reactions.get(npc)?;
        let mut sum: i64 = 0;
        for (t, weight) in w {
            sum = sum.saturating_add(weight.saturating_mul(self.persona_values.get(t).copied().unwrap_or(0)));
        }
        Some(if sum >= *threshold { met.clone() } else { unmet.clone() })
    }

    /// Family 6: an experiment reveals one cell. Returns
    /// the branch unlocked when this reveal completes its
    /// region, if any.
    pub fn discover(&mut self, defs: &RelDefs, def: &str, character: &str, region: &str, cell: &str) -> Option<String> {
        let d = defs.discovery.get(def)?;
        let cells = d.regions.get(region)?;
        if !cells.contains(&cell.to_string()) { return None; }
        let set = self.revealed.entry(def.into()).or_default().entry(character.into()).or_default();
        set.insert(cell.into());
        if cells.iter().all(|c| set.contains(c)) { d.unlocks.get(region).cloned() } else { None }
    }

    /// Family 6: whether a region's map is complete.
    pub fn region_complete(&self, defs: &RelDefs, def: &str, character: &str, region: &str) -> bool {
        let Some(d) = defs.discovery.get(def) else { return false };
        let Some(cells) = d.regions.get(region) else { return false };
        let set = self.revealed.get(def).and_then(|m| m.get(character));
        cells.iter().all(|c| set.is_some_and(|s| s.contains(c)))
    }

    /// Family 7: feed the concealed accumulator (a
    /// dishonesty event of the given weight).
    pub fn accumulate(&mut self, defs: &RelDefs, def: &str, character: &str, weight: i64) {
        if !defs.accumulators.contains_key(def) { return; }
        let e = self.accumulator_values.entry(def.into()).or_default().entry(character.into()).or_insert(0);
        *e = e.saturating_add(weight.max(0));
    }

    /// Family 7: the behaviour tier the accumulator has
    /// crossed — the only visible face of the hidden value.
    pub fn accumulator_tier(&self, defs: &RelDefs, def: &str, character: &str) -> Option<String> {
        let d = defs.accumulators.get(def)?;
        let v = self.accumulator_values.get(def).and_then(|m| m.get(character)).copied().unwrap_or(0);
        let mut tier = None;
        for (threshold, name) in &d.tiers {
            if v >= *threshold { tier = Some(name.clone()); }
        }
        tier
    }

    /// Family 7: the ending selected at the top tier.
    pub fn accumulator_ending(&self, defs: &RelDefs, def: &str, character: &str) -> Option<String> {
        let d = defs.accumulators.get(def)?;
        let top = d.tiers.last()?.1.clone();
        if self.accumulator_tier(defs, def, character) == Some(top) { d.top_ending.clone() } else { None }
    }

    /// Family 8: adjust reputation in one district only.
    pub fn reputation_apply(&mut self, defs: &RelDefs, def: &str, district: &str, delta: i64) {
        let Some(d) = defs.reputations.get(def) else { return };
        if !d.districts.contains(&district.to_string()) { return; }
        let e = self.reputation_values.entry(def.into()).or_default().entry(district.into()).or_insert(0);
        *e = clamp(e.saturating_add(delta), -d.bound, d.bound);
    }

    /// Family 8: reputation in one district (no global
    /// accessor exists by design).
    pub fn reputation_in(&self, def: &str, district: &str) -> i64 {
        self.reputation_values.get(def).and_then(|m| m.get(district)).copied().unwrap_or(0)
    }

    /// Family 9: award faction points.
    pub fn faction_award(&mut self, defs: &RelDefs, def: &str, faction: &str, points: i64) {
        let Some(d) = defs.factions.get(def) else { return };
        if !d.factions.contains(&faction.to_string()) { return; }
        let e = self.faction_points.entry(def.into()).or_default().entry(faction.into()).or_insert(0);
        *e = e.saturating_add(points.max(0));
    }

    /// Family 9: the sole leader, if one faction strictly
    /// leads (ties lead nowhere — deterministic).
    pub fn faction_leader(&self, defs: &RelDefs, def: &str) -> Option<String> {
        let d = defs.factions.get(def)?;
        let pts = self.faction_points.get(def);
        let mut best: Option<(&String, i64)> = None;
        let mut tied = false;
        for f in &d.factions {
            let v = pts.and_then(|m| m.get(f)).copied().unwrap_or(0);
            match best {
                None => best = Some((f, v)),
                Some((_, bv)) if v > bv => { best = Some((f, v)); tied = false; }
                Some((_, bv)) if v == bv => tied = true,
                _ => {}
            }
        }
        if tied { None } else { best.map(|(f, _)| f.clone()) }
    }

    /// Family 9: (group scene unlocked, ending) read.
    pub fn faction_gate(&self, defs: &RelDefs, def: &str) -> Option<(bool, Option<String>)> {
        let d = defs.factions.get(def)?;
        let leader = self.faction_leader(defs, def);
        let lead_pts = leader.as_ref().and_then(|l| self.faction_points.get(def)?.get(l)).copied().unwrap_or(0);
        let ending = if leader.is_some() && lead_pts >= d.ending_threshold { leader.clone() } else { None };
        Some((leader.is_some(), ending))
    }

    /// Family 10: advance one tick — every pressure meter
    /// gains its ambient rate.
    pub fn tick(&mut self, defs: &RelDefs) {
        self.tick += 1;
        for (id, d) in &defs.pressures {
            let e = self.pressure_values.entry(id.clone()).or_insert(0);
            *e = clamp(e.saturating_add(d.rate_per_tick), 0, d.ceiling);
        }
    }

    /// Family 10: a relief event lowers one meter.
    pub fn pressure_relieve(&mut self, defs: &RelDefs, def: &str, amount: i64) {
        let Some(d) = defs.pressures.get(def) else { return };
        let e = self.pressure_values.entry(def.into()).or_insert(0);
        *e = clamp(e.saturating_sub(amount.max(0)), 0, d.ceiling);
    }

    /// Family 10: whether an interaction is currently
    /// gated by its meter.
    pub fn pressure_gated(&self, defs: &RelDefs, def: &str, interaction: &str) -> bool {
        let Some(d) = defs.pressures.get(def) else { return false };
        if !d.gated_interactions.contains(&interaction.to_string()) { return false; }
        self.pressure_values.get(def).copied().unwrap_or(0) >= d.gate_threshold
    }

    /// Family 11: set a character's cycle start day.
    pub fn cycle_start(&mut self, defs: &RelDefs, def: &str, character: &str, day: i64) {
        if !defs.cycles.contains_key(def) { return; }
        self.cycle_starts.entry(def.into()).or_default().insert(character.into(), day);
    }

    /// Family 11: the character's phase on `day`.
    pub fn cycle_phase(&self, defs: &RelDefs, def: &str, character: &str, day: i64) -> Option<CyclePhase> {
        let d = defs.cycles.get(def)?;
        let start = self.cycle_starts.get(def).and_then(|m| m.get(character)).copied()?;
        let pos = (day - start).rem_euclid(d.cycle_days) + 1;
        Some(if pos <= d.resting_until { CyclePhase::Resting }
        else if pos <= d.rising_until { CyclePhase::Rising }
        else if pos <= d.peak_until { CyclePhase::Peak }
        else { CyclePhase::Fading })
    }

    /// Family 11: resolve an encounter outcome.
    pub fn cycle_outcome(&self, defs: &RelDefs, def: &str, character: &str, day: i64, desire: i64, protected: bool) -> Option<CycleOutcome> {
        let d = defs.cycles.get(def)?;
        if protected { return Some(CycleOutcome::Protected); }
        let phase = self.cycle_phase(defs, def, character, day)?;
        Some(if phase == CyclePhase::Peak && desire >= d.desire_threshold {
            CycleOutcome::Conceived
        } else {
            CycleOutcome::NotConceived
        })
    }

    /// Family 12: post a relationship-stat change to the
    /// diegetic feed (the feed is the stat surface).
    pub fn phone_post(&mut self, character: &str, stat: &str, value: i64) {
        let tick = self.tick;
        self.feed.push(FeedEntry { tick, character: character.into(), stat: stat.into(), value });
    }

    /// Family 12: whether an app is on the phone hub
    /// (gallery/replay included as ordinary apps).
    pub fn phone_has_app(&self, defs: &RelDefs, app: &str) -> bool {
        defs.phone.as_ref().is_some_and(|p| p.apps.contains(&app.to_string()))
    }

    /// Family 13: equip an item for a character.
    pub fn equip(&mut self, character: &str, item: &str) {
        self.equipped.entry(character.into()).or_default().insert(item.into());
    }

    /// Family 13: the dialogue moves the equipped loadout
    /// grants, sorted and deduplicated.
    pub fn loadout_moves(&self, defs: &RelDefs, def: &str, character: &str) -> Vec<String> {
        let Some(d) = defs.loadouts.get(def) else { return Vec::new() };
        let mut moves = BTreeSet::new();
        if let Some(items) = self.equipped.get(character) {
            for item in items {
                if let Some(ms) = d.item_moves.get(item) {
                    for m in ms { moves.insert(m.clone()); }
                }
            }
        }
        moves.into_iter().collect()
    }

    /// Family 13: conversation-battle resolution — total
    /// equipped move power meets the threshold.
    pub fn loadout_wins(&self, defs: &RelDefs, def: &str, character: &str) -> bool {
        let Some(d) = defs.loadouts.get(def) else { return false };
        let total: i64 = self.loadout_moves(defs, def, character).iter()
            .map(|m| d.move_power.get(m).copied().unwrap_or(0)).sum();
        total >= d.win_threshold
    }

    /// Family 14: set a plain character stat (gate input).
    pub fn char_stat_set(&mut self, character: &str, stat: &str, value: i64) {
        self.char_stats.entry(character.into()).or_default().insert(stat.into(), value);
    }

    /// Family 14: where a character is at (weekday, slot),
    /// if their routine puts them anywhere then.
    pub fn routine_where(&self, defs: &RelDefs, def: &str, character: &str, weekday: i64, slot: u32) -> Option<String> {
        let d = defs.routines.get(def)?;
        d.routines.get(character)?.iter()
            .find(|s| s.weekday == weekday && s.slot == slot)
            .map(|s| s.district.clone())
    }

    /// Family 14: findable = routine places them here/now
    /// AND the stat-combination gate holds.
    pub fn routine_findable(&self, defs: &RelDefs, def: &str, character: &str, weekday: i64, slot: u32, district: &str) -> bool {
        if self.routine_where(defs, def, character, weekday, slot).as_deref() != Some(district) {
            return false;
        }
        let Some(d) = defs.routines.get(def) else { return false };
        if let Some(gate) = d.stat_gates.get(character) {
            for (stat, min) in gate {
                let v = self.char_stats.get(character).and_then(|m| m.get(stat)).copied().unwrap_or(0);
                if v < *min { return false; }
            }
        }
        true
    }
}
