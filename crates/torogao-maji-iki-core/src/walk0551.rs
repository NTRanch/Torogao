//! Pass-3 adaptation of the Maji_Iki 0.551 autowalk cores
//! (comprehension map: `MAJI-0551-COMPREHENSION-PASS3-20261227.md`).
//!
//! Scope: the 16-direction danger scorer (`AutoWalkDirScore`),
//! the tactic table system (`AutoWalkTactics`), and the pure
//! steering cores of `AutoWalkSteering`/`AutoWalkController`
//! that do not need the live field: circle-reachability searches
//! over a host geometry trait, pickup-block bookkeeping, the
//! progress (slow/stuck/stalled) tracker and its cures, the
//! stray-intercept orbit math, the walk-target spec grammar, the
//! contact-distance table, and the lever-gacha rotation.
//!
//! The live steering evaluation (`SteerCore`, the seek/avoid
//! tables against live charas, the ring steering set) reads the
//! game's scene graph per frame and stays with the host; its
//! mechanics are documented entry by entry in the comprehension
//! map, and its per-item dispositions are in the crate ledger.

use crate::config0551::AutoPlayConfigData;

// ---------------------------------------------------------------------
// AutoWalkDirScore: 16-direction danger accumulation + choice.
// ---------------------------------------------------------------------

/// The 16-direction danger scorer. One scoring round runs
/// `begin`, then any number of `term` + penalty/block calls,
/// then `choose`.
#[derive(Debug, Clone)]
pub struct DirScore {
    dirs: [(f32, f32); 16],
    dir_cs: [(f32, f32); 16],
    danger: [f32; 16],
    block_mask: [u16; 16],
    term: i32,
    term_threat: bool,
    /// `ThreatBlocked`: a threat term fully blocked some direction.
    pub threat_blocked: bool,
    /// `AnyDanger`: any positive danger was added this round.
    pub any_danger: bool,
    /// `LastAllBlocked` from the most recent `choose`.
    pub last_all_blocked: bool,
    /// `LastDir` from the most recent `choose`.
    pub last_dir: i32,
}

impl Default for DirScore {
    fn default() -> Self {
        Self::new()
    }
}

impl DirScore {
    pub fn new() -> Self {
        let mut dirs = [(0.0, 0.0); 16];
        for (i, d) in dirs.iter_mut().enumerate() {
            let f = i as f32 * (std::f32::consts::PI / 8.0);
            *d = (f.cos(), f.sin());
        }
        DirScore {
            dirs,
            dir_cs: dirs,
            danger: [0.0; 16],
            block_mask: [0; 16],
            term: -1,
            term_threat: false,
            threat_blocked: false,
            any_danger: false,
            last_all_blocked: false,
            last_dir: -1,
        }
    }

    /// `Dir(k)`: the k-th of the 16 compass directions.
    pub fn dir(&self, k: usize) -> (f32, f32) {
        self.dirs[k]
    }

    /// `DirCs(k)`: the k-th direction in circle space (after
    /// `begin` applied the map rate).
    pub fn dir_cs(&self, k: usize) -> (f32, f32) {
        self.dir_cs[k]
    }

    /// The accumulated danger for direction `k`.
    pub fn danger(&self, k: usize) -> f32 {
        self.danger[k]
    }

    /// `Begin(mapRate)`: resets the round and rebuilds the
    /// circle-space directions with the y axis scaled by the map
    /// rate (a non-positive rate reads as 1).
    pub fn begin(&mut self, map_rate: f32) {
        let rate = if map_rate > 0.0 { map_rate } else { 1.0 };
        for i in 0..16 {
            self.danger[i] = 0.0;
            let v = (self.dirs[i].0, self.dirs[i].1 / rate);
            let mag = (v.0 * v.0 + v.1 * v.1).sqrt();
            self.dir_cs[i] = (v.0 / mag, v.1 / mag);
        }
        self.block_mask = [0; 16];
        self.threat_blocked = false;
        self.any_danger = false;
        self.last_all_blocked = false;
        self.last_dir = -1;
    }

    /// `Term(t, threat)`: selects the avoid term that subsequent
    /// adds are attributed to.
    pub fn term(&mut self, t: i32, threat: bool) {
        self.term = t;
        self.term_threat = threat;
    }

    fn add(&mut self, k: usize, v: f32) {
        if v <= 0.0 {
            return;
        }
        self.danger[k] += v;
        self.any_danger = true;
        if v >= 1.0 {
            if (0..16).contains(&self.term) {
                self.block_mask[self.term as usize] |= 1 << k;
            }
            if self.term_threat {
                self.threat_blocked = true;
            }
        }
    }

    /// `Penalty(uAway, amount, cs)`: adds danger facing away from
    /// `u_away`, per-direction contribution capped at 0.9.
    pub fn penalty(&mut self, u_away: (f32, f32), amount: f32, cs: bool) {
        let capped = amount.min(0.9);
        if capped <= 0.0 {
            return;
        }
        let table = if cs { self.dir_cs } else { self.dirs };
        for (i, dir) in table.iter().enumerate() {
            let away = -(u_away.0 * dir.0 + u_away.1 * dir.1);
            if away > 0.0 {
                self.add(i, capped * away);
            }
        }
    }

    /// `Block(uAway, cosLimit, amount, gradient, cs)`: full
    /// danger inside the cone opposite `u_away`; with `gradient`,
    /// a scaled falloff outside it.
    pub fn block(
        &mut self,
        u_away: (f32, f32),
        cos_limit: f32,
        amount: f32,
        gradient: bool,
        cs: bool,
    ) {
        if amount <= 0.0 {
            return;
        }
        let table = if cs { self.dir_cs } else { self.dirs };
        for (i, dir) in table.iter().enumerate() {
            let facing = -(u_away.0 * dir.0 + u_away.1 * dir.1);
            if facing > cos_limit {
                self.add(i, amount);
            } else if gradient {
                self.add(i, 0.3 * amount * (1.0 + facing) / (1.0 + cos_limit));
            }
        }
    }

    /// `ConeCos(rHit, dist)`: the cosine limit of a hit circle's
    /// cone plus one direction step; 0 when the circle already
    /// covers the origin or the cone reaches a half plane.
    pub fn cone_cos(r_hit: f32, dist: f32) -> f32 {
        if dist <= r_hit || dist < 0.001 {
            return 0.0;
        }
        let angle = (r_hit / dist).clamp(0.0, 1.0).asin() + std::f32::consts::PI / 8.0;
        if angle < std::f32::consts::FRAC_PI_2 {
            return angle.cos();
        }
        0.0
    }

    /// `BlockDir(k)`: fully blocks one direction.
    pub fn block_dir(&mut self, k: usize) {
        self.add(k, 1.0);
    }

    /// `AddDir(k, amount)`.
    pub fn add_dir(&mut self, k: usize, amount: f32) {
        self.add(k, amount);
    }

    /// `PenaltyDir(k, v)`: a single-direction penalty, capped
    /// at 0.9.
    pub fn penalty_dir(&mut self, k: usize, v: f32) {
        self.add(k, v.min(0.9));
    }

    /// `Choose(seek, escape, prev)`: picks the direction index.
    /// Open directions (danger < 1) score seek alignment minus
    /// their danger, plus a 0.05 continuity bonus toward `prev`;
    /// with no seek vector, escape mode scores half the opposite
    /// direction's (capped) danger. When every direction is
    /// blocked, all are candidates and the score is
    /// −danger + 0.01 · alignment.
    pub fn choose(&mut self, seek: (f32, f32), escape: bool, prev: i32) -> i32 {
        let has_seek = seek.0 * seek.0 + seek.1 * seek.1 > 1e-6;
        let open = self.danger.iter().filter(|d| **d < 1.0).count();
        let all_blocked = open == 0;
        let mut best = 0;
        let mut best_score = f32::NEG_INFINITY;
        for j in 0..16 {
            if all_blocked || self.danger[j] < 1.0 {
                let align = if has_seek {
                    (seek.0 * self.dirs[j].0 + seek.1 * self.dirs[j].1).max(0.0)
                } else if escape {
                    0.5 * self.danger[(j + 8) % 16].min(1.0)
                } else {
                    0.0
                };
                let mut score = if all_blocked {
                    -self.danger[j] + 0.01 * align
                } else {
                    align - self.danger[j]
                };
                if (0..16).contains(&prev) {
                    let p = prev as usize;
                    score += 0.05
                        * (self.dirs[j].0 * self.dirs[p].0 + self.dirs[j].1 * self.dirs[p].1)
                            .max(0.0);
                }
                if score > best_score {
                    best_score = score;
                    best = j;
                }
            }
        }
        self.last_all_blocked = all_blocked;
        self.last_dir = best as i32;
        best as i32
    }

    /// `Nearest(v)`: the direction index with the largest dot
    /// product with `v`.
    pub fn nearest(&self, v: (f32, f32)) -> i32 {
        let mut best = 0;
        let mut best_dot = f32::NEG_INFINITY;
        for (i, dir) in self.dirs.iter().enumerate() {
            let dot = v.0 * dir.0 + v.1 * dir.1;
            if dot > best_dot {
                best_dot = dot;
                best = i;
            }
        }
        best as i32
    }

    /// `TopBlocker()`: the term index whose block mask covers the
    /// most directions, with that count; (−1, 0) when none.
    pub fn top_blocker(&self) -> (i32, i32) {
        let mut best = -1;
        let mut best_count = 0;
        for (i, mask) in self.block_mask.iter().enumerate() {
            let count = mask.count_ones() as i32;
            if count > best_count {
                best_count = count;
                best = i as i32;
            }
        }
        (best, best_count)
    }
}

// ---------------------------------------------------------------------
// AutoWalkTactics: the tactic table, overrides, typed accessors.
// ---------------------------------------------------------------------

/// Tactic slot indices (`AutoWalkTactics` constants).
pub mod tactic {
    pub const PATROL: usize = 0;
    pub const FARM: usize = 1;
    pub const CAMP: usize = 2;
    pub const WEDGE: usize = 3;
    pub const CROUCH: usize = 4;
    pub const HOLE_PUSH: usize = 5;
    pub const SPIRIT: usize = 6;
    pub const INTERCEPT: usize = 7;
    pub const STOMP: usize = 8;
    pub const SIEGE: usize = 9;
    pub const RING: usize = 10;
    pub const PICKUP: usize = 11;
    pub const EVADE: usize = 12;
    pub const NOISE_SHAPE: usize = 13;
    pub const NOISE_COUNTER: usize = 14;
    pub const DANGER: usize = 15;
}

/// One tactic value (`Val`): a default plus an optional
/// stage-specific value.
#[derive(Debug, Clone, Copy)]
pub struct TacticVal {
    pub key: &'static str,
    pub def: f32,
    pub stage: i32,
    pub stage_val: f32,
}

impl TacticVal {
    const fn new(key: &'static str, def: f32) -> Self {
        TacticVal {
            key,
            def,
            stage: 0,
            stage_val: def,
        }
    }

    const fn staged(key: &'static str, def: f32, stage: i32, stage_val: f32) -> Self {
        TacticVal {
            key,
            def,
            stage,
            stage_val,
        }
    }

    /// `At(st)`: the stage value only on its own stage.
    pub fn at(&self, st: i32) -> f32 {
        if self.stage == 0 || st != self.stage {
            return self.def;
        }
        self.stage_val
    }
}

/// One tactic row of the table (`Tactic`).
#[derive(Debug, Clone)]
pub struct TacticDef {
    pub name: &'static str,
    /// Seek-row names this tactic serves.
    pub rows: &'static [&'static str],
    pub vals: &'static [TacticVal],
    /// `hasEnabled`: the first value is `enabled`.
    pub has_enabled: bool,
}

const fn str_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

const fn tactic_def(
    name: &'static str,
    rows: &'static [&'static str],
    vals: &'static [TacticVal],
) -> TacticDef {
    let has_enabled = !vals.is_empty() && str_eq(vals[0].key, "enabled");
    TacticDef {
        name,
        rows,
        vals,
        has_enabled,
    }
}

/// The full tactic table (`TACTIC_TABLE` slots 0–14 plus the
/// row-less `DANGER_VALUES` at slot 15), in slot order.
pub static TACTIC_TABLE: [TacticDef; 16] = [
    tactic_def(
        "patrol",
        &["patrol"],
        &[
            TacticVal::new("enabled", 1.0),
            TacticVal::staged("radius_ratio", 0.7, 3, 0.35),
            TacticVal::new("period", 180.0),
        ],
    ),
    tactic_def(
        "farm",
        &["farm"],
        &[
            TacticVal::new("enabled", 1.0),
            TacticVal::new("hp_floor", 0.5),
        ],
    ),
    tactic_def(
        "camp",
        &["camp"],
        &[
            TacticVal::new("enabled", 1.0),
            TacticVal::new("leash", 50.0),
            TacticVal::new("avoid_scale", 0.2),
            TacticVal::new("drain_hp_floor", 0.4),
        ],
    ),
    tactic_def(
        "noise_wedge",
        &["noise_wedge"],
        &[
            TacticVal::staged("enabled", 0.0, 5, 1.0),
            TacticVal::new("engage", 120.0),
            TacticVal::new("inner", 0.6),
            TacticVal::new("through", 0.0),
        ],
    ),
    tactic_def(
        "crouch_fire",
        &["crouch_fire"],
        &[
            TacticVal::new("enabled", 1.0),
            TacticVal::new("range", 110.0),
            TacticVal::new("safe", 12.0),
            TacticVal::new("fast_speed", 0.3),
            TacticVal::new("fast_radius", 0.0),
        ],
    ),
    tactic_def(
        "hole_push",
        &["hole_push"],
        &[
            TacticVal::new("enabled", 0.0),
            TacticVal::new("range", 90.0),
        ],
    ),
    tactic_def(
        "spirit_lure",
        &["spirit_lure"],
        &[
            TacticVal::new("enabled", 0.0),
            TacticVal::new("charge_target", 1.33),
            TacticVal::new("standoff", 110.0),
        ],
    ),
    tactic_def(
        "intercept",
        &["intercept_wait"],
        &[TacticVal::new("enabled", 1.0)],
    ),
    tactic_def("stomp", &["stomp"], &[TacticVal::new("enabled", 1.0)]),
    tactic_def(
        "siege",
        &["boss_siege"],
        &[
            TacticVal::new("enabled", 1.0),
            TacticVal::new("dist", 60.0),
            TacticVal::new("ticks", 600.0),
            TacticVal::new("ring_shield", 0.0),
            TacticVal::new("ring_shield_margin", 16.0),
            TacticVal::new("ring_shield_reach", 260.0),
        ],
    ),
    tactic_def(
        "ring",
        &["ring_escape", "ring_rescue", "ring_needed", "ring"],
        &[
            TacticVal::new("enabled", 1.0),
            TacticVal::new("unseal_min_deck_lv", 0.0),
            TacticVal::new("rescue", 0.0),
        ],
    ),
    tactic_def(
        "pickup",
        &["pickup_near", "pickup"],
        &[
            TacticVal::new("enabled", 1.0),
            TacticVal::staged("ink_box_clear_radius", 0.0, 3, 60.0),
            TacticVal::new("near_rush", 80.0),
        ],
    ),
    tactic_def(
        "evade",
        &[],
        &[
            TacticVal::new("boss_margin", 40.0),
            TacticVal::new("boss_margin_danger", 120.0),
            TacticVal::new("ring_radius", 0.0),
        ],
    ),
    tactic_def(
        "noise_shape",
        &["noise_cone_pass", "noise_wide_band"],
        &[
            TacticVal::new("enabled", 0.0),
            TacticVal::new("cone_margin_deg", 15.0),
            TacticVal::new("side_margin", 32.0),
            TacticVal::new("band_margin", 32.0),
            TacticVal::new("band_engage", 120.0),
            TacticVal::new("prep_dist", 270.0),
            TacticVal::new("side_run", 120.0),
            TacticVal::new("pass_dist", 90.0),
        ],
    ),
    tactic_def(
        "noise_counter",
        &["noise_counter_flee"],
        &[TacticVal::new("enabled", 1.0)],
    ),
    tactic_def(
        "danger",
        &[],
        &[
            TacticVal::new("zako_contact_band", 12.0),
            TacticVal::new("bullet_dodge_radius", 70.0),
            TacticVal::new("windup_flee", 0.0),
            TacticVal::new("star_guard", 1.0),
        ],
    ),
];

/// The legacy config-key map (`LEGACY_KEYS`): config field name
/// → (tactic name, value key).
pub static LEGACY_KEYS: [(&str, &str, &str); 25] = [
    ("patrol_radius_ratio", "patrol", "radius_ratio"),
    ("patrol_period", "patrol", "period"),
    ("slow_circle_hp_threshold_ratio", "farm", "hp_floor"),
    ("camp_leash", "camp", "leash"),
    ("camp_avoid_scale", "camp", "avoid_scale"),
    ("camp_drain_hp_floor", "camp", "drain_hp_floor"),
    ("noise_wedge", "noise_wedge", "enabled"),
    ("crouch_fire", "crouch_fire", "enabled"),
    ("crouch_fire_range", "crouch_fire", "range"),
    ("crouch_fire_safe", "crouch_fire", "safe"),
    ("crouch_fire_fast_speed", "crouch_fire", "fast_speed"),
    ("crouch_fire_fast_radius", "crouch_fire", "fast_radius"),
    ("hole_push", "hole_push", "enabled"),
    ("hole_push_range", "hole_push", "range"),
    ("spirit_lure", "spirit_lure", "enabled"),
    ("spirit_charge_target", "spirit_lure", "charge_target"),
    ("boss_siege_dist", "siege", "dist"),
    ("ring_unseal_min_deck_lv", "ring", "unseal_min_deck_lv"),
    ("ink_box_clear_radius", "pickup", "ink_box_clear_radius"),
    ("boss_avoid_margin", "evade", "boss_margin"),
    ("boss_avoid_margin_danger", "evade", "boss_margin_danger"),
    ("ring_avoid_radius", "evade", "ring_radius"),
    ("zako_contact_band", "danger", "zako_contact_band"),
    ("bullet_dodge_radius", "danger", "bullet_dodge_radius"),
    ("boss_windup_flee", "danger", "windup_flee"),
];

/// `LegacyValue(d, k)`: a legacy config field read as a float
/// (booleans as 0/1); NaN for unknown keys.
pub fn legacy_value(d: &AutoPlayConfigData, key: &str) -> f32 {
    fn b(v: bool) -> f32 {
        if v { 1.0 } else { 0.0 }
    }
    match key {
        "patrol_radius_ratio" => d.patrol_radius_ratio,
        "patrol_period" => d.patrol_period as f32,
        "slow_circle_hp_threshold_ratio" => d.slow_circle_hp_threshold_ratio,
        "camp_leash" => d.camp_leash as f32,
        "camp_avoid_scale" => d.camp_avoid_scale,
        "camp_drain_hp_floor" => d.camp_drain_hp_floor,
        "noise_wedge" => b(d.noise_wedge),
        "crouch_fire" => b(d.crouch_fire),
        "crouch_fire_range" => d.crouch_fire_range,
        "crouch_fire_safe" => d.crouch_fire_safe,
        "crouch_fire_fast_speed" => d.crouch_fire_fast_speed,
        "crouch_fire_fast_radius" => d.crouch_fire_fast_radius,
        "hole_push" => b(d.hole_push),
        "hole_push_range" => d.hole_push_range,
        "spirit_lure" => b(d.spirit_lure),
        "spirit_charge_target" => d.spirit_charge_target,
        "boss_siege_dist" => d.boss_siege_dist,
        "ring_unseal_min_deck_lv" => d.ring_unseal_min_deck_lv as f32,
        "ink_box_clear_radius" => d.ink_box_clear_radius,
        "boss_avoid_margin" => d.boss_avoid_margin,
        "boss_avoid_margin_danger" => d.boss_avoid_margin_danger,
        "ring_avoid_radius" => d.ring_avoid_radius,
        "zako_contact_band" => d.zako_contact_band,
        "bullet_dodge_radius" => d.bullet_dodge_radius,
        "boss_windup_flee" => b(d.boss_windup_flee),
        _ => f32::NAN,
    }
}

/// `TryParseVal(s)`: `true`/`True` → 1, `false`/`False` → 0,
/// else an invariant float parse.
pub fn try_parse_tactic_val(s: &str) -> Option<f32> {
    match s {
        "true" | "True" => Some(1.0),
        "false" | "False" => Some(0.0),
        _ => s.parse::<f32>().ok(),
    }
}

/// `ScanTopKeys(json)`: the depth-1 key names of a JSON object
/// text, by the original's hand scanner (strings may contain
/// backslash escapes; only keys at depth exactly 1 followed by
/// `:` count).
pub fn scan_top_keys(json: &str) -> Vec<String> {
    let chars: Vec<char> = json.chars().collect();
    let mut keys = Vec::new();
    let mut depth: i32 = 0;
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '"' => {
                let mut text = String::new();
                let mut j = i + 1;
                while j < chars.len() && chars[j] != '"' {
                    if chars[j] == '\\' && j + 1 < chars.len() {
                        j += 1;
                    }
                    if j < chars.len() {
                        text.push(chars[j]);
                    }
                    j += 1;
                }
                let mut k = j + 1;
                while k < chars.len() && chars[k].is_whitespace() {
                    k += 1;
                }
                if depth == 1 && k < chars.len() && chars[k] == ':' && !keys.contains(&text) {
                    keys.push(text);
                }
                i = j;
            }
            '[' | '{' => depth += 1,
            ']' | '}' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    keys
}

/// The tactic override state (`_ovr` plus the summary memory).
#[derive(Debug, Clone)]
pub struct Tactics {
    ovr: Vec<Vec<f32>>,
    last_summary: Option<String>,
}

impl Default for Tactics {
    fn default() -> Self {
        Self::new()
    }
}

/// What `LoadOverrides` decided, for the host to log: items that
/// failed to parse (the original logs a warning plus a
/// `TACTIC_OVERRIDE_UNKNOWN` event per item) and the new summary
/// when it changed (the original logs `TACTIC_OVERRIDES`).
#[derive(Debug, Clone, PartialEq)]
pub struct OverrideLoad {
    pub unknown_items: Vec<String>,
    pub summary_event: Option<String>,
}

impl Tactics {
    pub fn new() -> Self {
        Tactics {
            ovr: TACTIC_TABLE
                .iter()
                .map(|t| vec![f32::NAN; t.vals.len()])
                .collect(),
            last_summary: None,
        }
    }

    fn set_ovr(&mut self, tactic_name: &str, key: &str, v: f32) -> bool {
        if v.is_nan() {
            return false;
        }
        for (i, t) in TACTIC_TABLE.iter().enumerate() {
            if t.name != tactic_name {
                continue;
            }
            for (j, val) in t.vals.iter().enumerate() {
                if val.key == key {
                    self.ovr[i][j] = v;
                    return true;
                }
            }
            return false;
        }
        false
    }

    /// `LoadOverrides(json, d)`: resets all overrides, applies
    /// legacy keys present at the config JSON's top level, then
    /// the `tactic.key=value;…` list in `d.tactic_overrides`
    /// (split on `;` and newlines).
    pub fn load_overrides(
        &mut self,
        json: Option<&str>,
        data: Option<&AutoPlayConfigData>,
    ) -> OverrideLoad {
        for row in self.ovr.iter_mut() {
            for v in row.iter_mut() {
                *v = f32::NAN;
            }
        }
        let mut summary = String::new();
        let mut unknown_items = Vec::new();
        if let (Some(json), Some(d)) = (json, data) {
            let top = scan_top_keys(json);
            for (legacy, tactic_name, key) in LEGACY_KEYS {
                if top.iter().any(|k| k == legacy)
                    && self.set_ovr(tactic_name, key, legacy_value(d, legacy))
                {
                    summary.push_str(&format!("{legacy}->{tactic_name}.{key} "));
                }
            }
            for item in d.tactic_overrides.split([';', '\n']) {
                let item = item.trim();
                if item.is_empty() {
                    continue;
                }
                let parsed = (|| -> Option<()> {
                    let eq = item.find('=')?;
                    let dot = item.find('.')?;
                    if dot > eq {
                        return None;
                    }
                    let v = try_parse_tactic_val(item[eq + 1..].trim())?;
                    if self.set_ovr(item[..dot].trim(), item[dot + 1..eq].trim(), v) {
                        Some(())
                    } else {
                        None
                    }
                })();
                if parsed.is_some() {
                    summary.push_str(&format!("{} ", item.replace(' ', "")));
                } else {
                    unknown_items.push(item.to_string());
                }
            }
        }
        let summary = summary.trim().to_string();
        let summary_event = if self.last_summary.as_deref() != Some(summary.as_str()) {
            self.last_summary = Some(summary.clone());
            Some(if summary.is_empty() {
                "-".to_string()
            } else {
                summary.replace(' ', ",")
            })
        } else {
            None
        };
        OverrideLoad {
            unknown_items,
            summary_event,
        }
    }

    /// `Get(t, key)`: the override when the harness is live and
    /// one is set, else the table value for the current stage.
    /// An unknown key logs an error in the original and reads 0 —
    /// here it returns 0 and `known` reports false so the host
    /// can log it.
    pub fn get(&self, t: usize, key: &str, stage: i32, harness: bool) -> f32 {
        self.get_known(t, key, stage, harness).0
    }

    /// `Get` with the known-key flag.
    pub fn get_known(&self, t: usize, key: &str, stage: i32, harness: bool) -> (f32, bool) {
        let tactic = &TACTIC_TABLE[t];
        for (i, val) in tactic.vals.iter().enumerate() {
            if val.key == key {
                if harness {
                    let o = self.ovr[t][i];
                    if !o.is_nan() {
                        return (o, true);
                    }
                }
                return (val.at(stage), true);
            }
        }
        (0.0, false)
    }

    /// `On(t)`: the tactic's `enabled` value when it has one;
    /// tactics without one are always on.
    pub fn on(&self, t: usize, stage: i32, harness: bool) -> bool {
        if TACTIC_TABLE[t].has_enabled {
            return self.get(t, "enabled", stage, harness) != 0.0;
        }
        true
    }

    /// `TacticOfRow(row)`: the tactic index serving a seek-row
    /// name, or −1.
    pub fn tactic_of_row(row: &str) -> i32 {
        for (i, t) in TACTIC_TABLE.iter().enumerate() {
            if t.rows.contains(&row) {
                return i as i32;
            }
        }
        -1
    }

    // Typed accessors (the original's @472–@636 surface). Each
    // takes the current stage and harness state for `Get`.
    pub fn patrol_radius_ratio(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::PATROL, "radius_ratio", s, h)
            .clamp(0.0, 0.95)
    }
    pub fn patrol_period(&self, s: i32, h: bool) -> i32 {
        (self.get(tactic::PATROL, "period", s, h) as i32).max(30)
    }
    pub fn farm_hp_floor(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::FARM, "hp_floor", s, h).clamp(0.0, 1.0)
    }
    pub fn camp_leash(&self, s: i32, h: bool) -> f32 {
        (self.get(tactic::CAMP, "leash", s, h) as i32).max(0) as f32
    }
    pub fn camp_avoid_scale(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::CAMP, "avoid_scale", s, h).clamp(0.0, 1.0)
    }
    pub fn camp_drain_hp_floor(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::CAMP, "drain_hp_floor", s, h)
            .clamp(0.0, 1.0)
    }
    pub fn crouch_range(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::CROUCH, "range", s, h).max(20.0)
    }
    pub fn crouch_safe(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::CROUCH, "safe", s, h).max(0.0)
    }
    pub fn crouch_fast_speed(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::CROUCH, "fast_speed", s, h)
    }
    pub fn crouch_fast_radius(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::CROUCH, "fast_radius", s, h).max(0.0)
    }
    pub fn hole_push_range(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::HOLE_PUSH, "range", s, h).max(20.0)
    }
    pub fn spirit_charge_target(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::SPIRIT, "charge_target", s, h).max(0.1)
    }
    pub fn ring_rescue(&self, s: i32, h: bool) -> bool {
        self.get(tactic::RING, "rescue", s, h) != 0.0
    }
    pub fn ring_unseal_min_deck_lv(&self, s: i32, h: bool) -> i32 {
        (self.get(tactic::RING, "unseal_min_deck_lv", s, h) as i32).max(0)
    }
    pub fn ink_box_clear_radius(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::PICKUP, "ink_box_clear_radius", s, h)
            .max(0.0)
    }
    pub fn boss_margin(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::EVADE, "boss_margin", s, h).max(1.0)
    }
    pub fn boss_margin_danger(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::EVADE, "boss_margin_danger", s, h).max(1.0)
    }
    pub fn ring_avoid_radius(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::EVADE, "ring_radius", s, h).max(0.0)
    }
    pub fn ring_shield(&self, s: i32, h: bool) -> bool {
        self.get(tactic::SIEGE, "ring_shield", s, h) != 0.0
    }
    pub fn ring_shield_margin(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::SIEGE, "ring_shield_margin", s, h)
            .clamp(4.0, 80.0)
    }
    pub fn ring_shield_reach(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::SIEGE, "ring_shield_reach", s, h).max(20.0)
    }
    pub fn zako_contact_band(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::DANGER, "zako_contact_band", s, h).max(0.0)
    }
    pub fn bullet_dodge_radius(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::DANGER, "bullet_dodge_radius", s, h)
            .max(0.0)
    }
    pub fn windup_flee(&self, s: i32, h: bool) -> bool {
        self.get(tactic::DANGER, "windup_flee", s, h) != 0.0
    }
    pub fn star_guard(&self, s: i32, h: bool) -> bool {
        self.get(tactic::DANGER, "star_guard", s, h) != 0.0
    }
    /// `NoiseShapeOn()`: false unless the harness is live.
    pub fn noise_shape_on(&self, s: i32, h: bool) -> bool {
        if h {
            return self.on(tactic::NOISE_SHAPE, s, h);
        }
        false
    }
    pub fn noise_cone_margin_deg(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::NOISE_SHAPE, "cone_margin_deg", s, h)
            .clamp(0.0, 60.0)
    }
    pub fn noise_side_margin(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::NOISE_SHAPE, "side_margin", s, h).max(0.0)
    }
    pub fn noise_band_margin(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::NOISE_SHAPE, "band_margin", s, h).max(0.0)
    }
    pub fn noise_band_engage(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::NOISE_SHAPE, "band_engage", s, h).max(0.0)
    }
    pub fn noise_cone_prep_dist(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::NOISE_SHAPE, "prep_dist", s, h).max(0.0)
    }
    pub fn noise_cone_side_run(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::NOISE_SHAPE, "side_run", s, h).max(16.0)
    }
    pub fn noise_cone_pass_dist(&self, s: i32, h: bool) -> f32 {
        self.get(tactic::NOISE_SHAPE, "pass_dist", s, h).max(0.0)
    }
}

/// The tactic on/off observer (`Observe`): a flip is accepted
/// only after 30 consecutive differing frames, and reported
/// with the frame the run started on.
#[derive(Debug, Clone)]
pub struct TacticObserver {
    on: [bool; 15],
    run: [i32; 15],
    since: [i64; 15],
}

impl Default for TacticObserver {
    fn default() -> Self {
        Self::new()
    }
}

/// A confirmed tactic flip (the original's `TACTIC_ON` event).
#[derive(Debug, Clone, PartialEq)]
pub struct TacticFlip {
    pub tactic: usize,
    pub on: bool,
    pub since_frame: i64,
}

impl TacticObserver {
    pub fn new() -> Self {
        TacticObserver {
            on: [false; 15],
            run: [0; 15],
            since: [0; 15],
        }
    }

    /// `Observe(t, on, frame)`: feed one frame's reading for
    /// tactic slot `t` (0–14); returns the flip when one confirms.
    pub fn observe(&mut self, t: usize, on: bool, frame: i64) -> Option<TacticFlip> {
        if on == self.on[t] {
            self.run[t] = 0;
            return None;
        }
        if self.run[t] == 0 {
            self.since[t] = frame;
        }
        self.run[t] += 1;
        if self.run[t] >= 30 {
            self.on[t] = on;
            self.run[t] = 0;
            return Some(TacticFlip {
                tactic: t,
                on,
                since_frame: self.since[t],
            });
        }
        None
    }
}

// ---------------------------------------------------------------------
// AutoWalkSteering cores over a host geometry trait.
// ---------------------------------------------------------------------

/// The field-geometry surface the steering searches read
/// (`FieldGeom` plus the gate/loop-edge state). Circles are
/// indexed 0–16 like the original.
pub trait CircleGeom {
    /// `FieldGeom.IsPresent(i)`.
    fn is_present(&self, i: usize) -> bool;
    /// `FieldGeom.Overlaps(a, b)`.
    fn overlaps(&self, a: usize, b: usize) -> bool;
    /// `PassableOverlap(a, b)` = `FieldGeom.IsPlayerPassable`.
    fn passable_overlap(&self, a: usize, b: usize) -> bool;
    /// `FieldGeom.IsLoopArena`.
    fn is_loop_arena(&self) -> bool;
    /// `FieldGeom.IsLoopDiagPair(a, b)`.
    fn is_loop_diag_pair(&self, a: usize, b: usize) -> bool;
    /// The 0↔1 field gate is open (`Cal.p.IsFieldGateOpen()`).
    fn gate_open(&self) -> bool;
    /// `FieldGeom.LoopEdgeOf(a, b)`: the loop edge index between
    /// two circles, or −1.
    fn loop_edge_of(&self, a: usize, b: usize) -> i32;
    /// `IsLoopEdgePullable` for the handcuff on `edge`: defined,
    /// state non-empty, not docked, dock not expired, no puller,
    /// lock open, anchor not resting.
    fn edge_pullable(&self, edge: usize) -> bool;
}

/// `ComputeReachableCircles(from)`: BFS over passable overlaps,
/// plus the 0↔1 gate pair while the gate is open, plus loop
/// diagonal pairs in a loop arena.
pub fn reachable_circles(g: &dyn CircleGeom, from: i32) -> [bool; 16] {
    let mut reach = [false; 16];
    if !(0..16).contains(&from) {
        return reach;
    }
    let from = from as usize;
    let mut queue = [0usize; 16];
    let mut head = 0;
    let mut tail = 0;
    queue[tail] = from;
    tail += 1;
    reach[from] = true;
    let gate = g.gate_open();
    while head < tail {
        let cur = queue[head];
        head += 1;
        for (i, reached) in reach.iter_mut().enumerate() {
            if !*reached
                && g.is_present(i)
                && (g.passable_overlap(cur, i)
                    || (gate && ((cur == 0 && i == 1) || (cur == 1 && i == 0)))
                    || (g.is_loop_arena() && g.is_loop_diag_pair(cur, i)))
            {
                *reached = true;
                queue[tail] = i;
                tail += 1;
            }
        }
    }
    reach
}

/// `CircleReachable(from, to)`: BFS over raw circle overlaps
/// only.
pub fn circle_reachable(g: &dyn CircleGeom, from: i32, to: i32) -> bool {
    if from == to {
        return true;
    }
    if !(0..16).contains(&from) || !(0..16).contains(&to) {
        return false;
    }
    if !g.is_present(from as usize) || !g.is_present(to as usize) {
        return false;
    }
    let (from, to) = (from as usize, to as usize);
    let mut seen = [false; 16];
    let mut queue = [0usize; 16];
    let mut head = 0;
    let mut tail = 0;
    queue[tail] = from;
    tail += 1;
    seen[from] = true;
    while head < tail {
        let cur = queue[head];
        head += 1;
        for (i, seen_i) in seen.iter_mut().enumerate() {
            if !*seen_i && g.is_present(i) && g.overlaps(cur, i) {
                if i == to {
                    return true;
                }
                *seen_i = true;
                queue[tail] = i;
                tail += 1;
            }
        }
    }
    false
}

/// `FirstDiagHopOnPath(from, to)`: BFS over passable overlaps
/// and loop diagonal pairs; returns the first diagonal hop
/// `(from, to)` on the found path, if the path uses one.
pub fn first_diag_hop(g: &dyn CircleGeom, from: i32, to: i32) -> Option<(i32, i32)> {
    if !g.is_loop_arena() || from < 0 || to < 0 || from >= 16 || to >= 16 || from == to {
        return None;
    }
    let (from, to) = (from as usize, to as usize);
    let mut prev = [-2i32; 16];
    let mut diag = [false; 16];
    let mut queue = [0usize; 16];
    let mut head = 0;
    let mut tail = 0;
    queue[tail] = from;
    tail += 1;
    prev[from] = -1;
    while head < tail && prev[to] == -2 {
        let cur = queue[head];
        head += 1;
        for (j, (prev_j, diag_j)) in prev.iter_mut().zip(diag.iter_mut()).enumerate() {
            if *prev_j == -2 && g.is_present(j) {
                let pass = g.passable_overlap(cur, j);
                let is_diag = !pass && g.is_loop_diag_pair(cur, j);
                if pass || is_diag {
                    *prev_j = cur as i32;
                    *diag_j = is_diag;
                    queue[tail] = j;
                    tail += 1;
                }
            }
        }
    }
    if prev[to] == -2 {
        return None;
    }
    let mut path = [0usize; 16];
    let mut n = 0;
    let mut cur = to;
    while cur != from && n < path.len() {
        path[n] = cur;
        n += 1;
        cur = prev[cur] as usize;
    }
    for idx in (0..n).rev() {
        let node = path[idx];
        if diag[node] {
            return Some((prev[node], node as i32));
        }
    }
    None
}

/// `FirstPullHopOnPath(from, to)`: BFS over passable overlaps,
/// loop diagonal pairs, and pullable loop edges; returns the
/// first pull hop `(from, to, edge)` on the found path.
pub fn first_pull_hop(g: &dyn CircleGeom, from: i32, to: i32) -> Option<(i32, i32, i32)> {
    if !g.is_loop_arena() || from < 0 || to < 0 || from >= 16 || to >= 16 || from == to {
        return None;
    }
    let (from, to) = (from as usize, to as usize);
    let mut prev = [-2i32; 16];
    let mut edge_of = [-1i32; 16];
    let mut queue = [0usize; 16];
    let mut head = 0;
    let mut tail = 0;
    queue[tail] = from;
    tail += 1;
    prev[from] = -1;
    while head < tail && prev[to] == -2 {
        let cur = queue[head];
        head += 1;
        for (j, (prev_j, edge_j)) in prev.iter_mut().zip(edge_of.iter_mut()).enumerate() {
            if *prev_j != -2 || !g.is_present(j) {
                continue;
            }
            let mut edge = -1;
            if !g.passable_overlap(cur, j) && !g.is_loop_diag_pair(cur, j) {
                let e = g.loop_edge_of(cur, j);
                if !(0..14).contains(&e) || !g.edge_pullable(e as usize) {
                    continue;
                }
                edge = e;
            }
            *prev_j = cur as i32;
            *edge_j = edge;
            queue[tail] = j;
            tail += 1;
        }
    }
    if prev[to] == -2 {
        return None;
    }
    let mut path = [0usize; 16];
    let mut n = 0;
    let mut cur = to;
    while cur != from && n < path.len() {
        path[n] = cur;
        n += 1;
        cur = prev[cur] as usize;
    }
    for idx in (0..n).rev() {
        let node = path[idx];
        if edge_of[node] >= 0 {
            return Some((prev[node], node as i32, edge_of[node]));
        }
    }
    None
}

/// `PickupKey(drop, tutorial, idx)`: drop items sort first,
/// then tutorial items, then the rest.
pub fn pickup_key(drop: bool, tutorial: bool, idx: i32) -> i32 {
    let class = if drop {
        1
    } else if tutorial {
        2
    } else {
        3
    };
    class * 100_000 + idx
}

/// The pickup block/contact memory (the `AutoWalkMemory`
/// pick-block arrays plus the stuck-contact counter).
#[derive(Debug, Clone)]
pub struct PickupMemory {
    block_key: [i32; 16],
    block_until: [i64; 16],
    stuck_key: i32,
    stuck_steps: i32,
}

impl Default for PickupMemory {
    fn default() -> Self {
        Self::new()
    }
}

impl PickupMemory {
    pub fn new() -> Self {
        PickupMemory {
            block_key: [0; 16],
            block_until: [0; 16],
            stuck_key: -1,
            stuck_steps: 0,
        }
    }

    /// `IsPickupBlocked(key)` at the given logic frame.
    pub fn is_blocked(&self, key: i32, frame: i64) -> bool {
        (0..16).any(|i| self.block_key[i] == key && self.block_until[i] > frame)
    }

    /// `BlockPickupKey(key)`: blocks for 1800 frames, evicting
    /// the earliest-expiring slot.
    pub fn block_key(&mut self, key: i32, frame: i64) {
        let mut slot = 0;
        for i in 0..16 {
            if self.block_until[i] < self.block_until[slot] {
                slot = i;
            }
        }
        self.block_key[slot] = key;
        self.block_until[slot] = frame + 1800;
    }

    /// `NotePickupContact(key)`: counts consecutive contact
    /// frames with one key; at 90 the key is blocked and the
    /// give-up is reported as `(key, steps)` (the original logs
    /// `AUTOWALK_PICKUP_GIVEUP`).
    pub fn note_contact(&mut self, key: i32, frame: i64) -> Option<(i32, i32)> {
        if key != self.stuck_key {
            self.stuck_key = key;
            self.stuck_steps = 0;
        }
        self.stuck_steps += 1;
        if self.stuck_steps >= 90 {
            self.block_key(key, frame);
            let steps = self.stuck_steps;
            self.stuck_key = -1;
            self.stuck_steps = 0;
            return Some((key, steps));
        }
        None
    }
}

/// One frame of progress-tracker input (`TickProgress`'s reads).
#[derive(Debug, Clone)]
pub struct ProgressSample {
    /// Player position this frame.
    pub pos: (f32, f32),
    /// The steering engaged a target this frame.
    pub engage: bool,
    /// The steering kind label (`""` for none).
    pub kind: String,
    /// `AutoWalkDirScore.LastAllBlocked` this frame.
    pub all_blocked: bool,
    /// Player HP (0 when no player object).
    pub player_hp: i32,
    /// Boss HP (−1 when no active boss).
    pub boss_hp: i32,
    /// `Save.break_counter`.
    pub break_counter: i32,
}

/// A progress-state transition (the original's counter bump +
/// `AUTOWALK_PROGRESS` event data + cure outcome).
#[derive(Debug, Clone, PartialEq)]
pub struct ProgressChange {
    /// The new progress value: `""`, `"slow"`, `"stuck"`, or
    /// `"stalled"` (`""` reads as `"ok"` in the event).
    pub value: String,
    /// The previous progress value.
    pub prev: String,
    pub slow_run: i32,
    pub idle_run: i32,
    pub blocked_run: i32,
    pub stuck_count: i32,
    pub quiet_ticks: i64,
    /// The cure outcome string (`""` reads as `"-"` in the event).
    pub act: String,
}

/// The steering memory the progress cures act on (the cure
/// fields of `AutoWalkMemory`).
#[derive(Debug, Clone)]
pub struct CureMemory {
    pub last_row: String,
    pub last_pick_key: i32,
    pub patrol_sign: i32,
    pub patrol_tick: i32,
    pub siege_left: i32,
    pub excl_row: String,
    pub excl_until: i64,
}

impl Default for CureMemory {
    fn default() -> Self {
        CureMemory {
            last_row: String::new(),
            last_pick_key: -1,
            patrol_sign: 1,
            patrol_tick: 0,
            siege_left: 0,
            excl_row: String::new(),
            excl_until: 0,
        }
    }
}

impl CureMemory {
    /// `ExcludeRow(row, ticks)`.
    pub fn exclude_row(&mut self, row: &str, ticks: i64, frame: i64) {
        self.excl_row = row.to_string();
        self.excl_until = frame + ticks;
    }

    /// `ProgressStage1(kind)`: the slow-state cure — patrol
    /// flips its sign, camp yields for 300 frames, a pickup row
    /// being avoided blocks its key.
    pub fn progress_stage1(
        &mut self,
        kind: &str,
        pickups: &mut PickupMemory,
        frame: i64,
    ) -> String {
        let row = self.last_row.clone();
        if row == "patrol" {
            self.patrol_sign = -self.patrol_sign;
            self.patrol_tick = 0;
            return "patrol_flip".to_string();
        }
        if row == "camp" {
            self.exclude_row("camp", 300, frame);
            return "camp_yield".to_string();
        }
        if row.starts_with("pickup") && self.last_pick_key >= 0 && kind.ends_with("_avoid") {
            pickups.block_key(self.last_pick_key, frame);
            return "pickup_block".to_string();
        }
        String::new()
    }

    /// `ProgressStage2()`: the stuck-state cure — a boss on the
    /// field starts a siege; a pickup row blocks its key;
    /// otherwise the current row is excluded for 1800 frames.
    /// Parts join with `+`.
    pub fn progress_stage2(
        &mut self,
        boss_on_field: bool,
        siege_ticks: i32,
        pickups: &mut PickupMemory,
        frame: i64,
    ) -> String {
        let mut text = String::new();
        if boss_on_field {
            self.siege_left = siege_ticks;
            text = "siege".to_string();
        }
        let row = self.last_row.clone();
        if row.starts_with("pickup") && self.last_pick_key >= 0 {
            pickups.block_key(self.last_pick_key, frame);
            if !text.is_empty() {
                text.push('+');
            }
            text.push_str("pickup_block");
        } else if !row.is_empty() && row != "override" && row != "boss_siege" {
            self.exclude_row(&row, 1800, frame);
            if !text.is_empty() {
                text.push('+');
            }
            text.push_str(&format!("excl:{row}"));
        }
        text
    }
}

/// The progress tracker (`TickProgress` state).
#[derive(Debug, Clone)]
pub struct ProgressTracker {
    last_x: f32,
    last_y: f32,
    slow_run: i32,
    idle_run: i32,
    blocked_run: i32,
    last_hp: i32,
    last_boss_hp: i32,
    last_break: i32,
    quiet_ticks: i64,
    stuck_count: i32,
    /// The current progress value (`_mem.progress`).
    pub progress: String,
}

impl Default for ProgressTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl ProgressTracker {
    pub fn new() -> Self {
        ProgressTracker {
            last_x: 0.0,
            last_y: 0.0,
            slow_run: 0,
            idle_run: 0,
            blocked_run: 0,
            last_hp: i32::MIN,
            last_boss_hp: i32::MIN,
            last_break: i32::MIN,
            quiet_ticks: 0,
            stuck_count: 0,
            progress: String::new(),
        }
    }

    /// `TickProgress(...)`: advances one frame and returns the
    /// transition when the progress value changes. Cure inputs
    /// (`boss_on_field`, `siege_ticks`) feed the stage cures.
    pub fn tick(
        &mut self,
        sample: &ProgressSample,
        cure: &mut CureMemory,
        pickups: &mut PickupMemory,
        frame: i64,
        boss_on_field: bool,
        siege_ticks: i32,
    ) -> Option<ProgressChange> {
        let dx = sample.pos.0 - self.last_x;
        let dy = sample.pos.1 - self.last_y;
        self.last_x = sample.pos.0;
        self.last_y = sample.pos.1;
        let moved = dx * dx + dy * dy >= 0.09;
        let kind = sample.kind.as_str();
        let idle = kind == "idle" || kind == "idle_threat";
        let hold = (!sample.engage && !idle)
            || kind.contains("_hold")
            || kind.starts_with("camp_drain")
            || kind.starts_with("spirit_wait");
        if moved || hold {
            self.slow_run = 0;
        } else {
            self.slow_run += 1;
        }
        if idle {
            self.idle_run += 1;
        } else {
            self.idle_run = 0;
        }
        if sample.all_blocked {
            self.blocked_run += 1;
        } else {
            self.blocked_run = 0;
        }
        if sample.player_hp != self.last_hp
            || sample.boss_hp != self.last_boss_hp
            || sample.break_counter != self.last_break
        {
            self.last_hp = sample.player_hp;
            self.last_boss_hp = sample.boss_hp;
            self.last_break = sample.break_counter;
            self.quiet_ticks = 0;
            self.stuck_count = 0;
        } else {
            self.quiet_ticks += 1;
        }
        let stuck_now = self.slow_run >= 360 || self.idle_run >= 240 || self.blocked_run >= 60;
        let prev = self.progress.clone();
        if stuck_now && prev != "stuck" && prev != "stalled" {
            self.stuck_count += 1;
        }
        let value = if (prev == "stalled" && self.quiet_ticks > 0)
            || self.quiet_ticks >= 36_000
            || (stuck_now && self.stuck_count >= 3)
        {
            "stalled".to_string()
        } else if stuck_now {
            "stuck".to_string()
        } else if self.slow_run >= 120 {
            "slow".to_string()
        } else {
            String::new()
        };
        if value == prev {
            return None;
        }
        self.progress = value.clone();
        let act = if value == "slow" {
            cure.progress_stage1(kind, pickups, frame)
        } else if value == "stuck" {
            cure.progress_stage2(boss_on_field, siege_ticks, pickups, frame)
        } else {
            String::new()
        };
        Some(ProgressChange {
            value,
            prev,
            slow_run: self.slow_run,
            idle_run: self.idle_run,
            blocked_run: self.blocked_run,
            stuck_count: self.stuck_count,
            quiet_ticks: self.quiet_ticks,
            act,
        })
    }
}

/// The stray-intercept tracker (`StrayInterceptPos` state): an
/// exponential moving average of the player's speed sampled
/// over the first 30 spawn ticks.
#[derive(Debug, Clone, Default)]
pub struct StrayIntercept {
    tick: i32,
    pos: (f32, f32),
    speed: f32,
}

impl StrayIntercept {
    pub fn new() -> Self {
        StrayIntercept::default()
    }

    /// `StrayInterceptPos(...)`: when the player is slow
    /// (< 0.3), the stray's orbit position itself; otherwise the
    /// first point on the rotated orbit offset (6-step increments
    /// of 0.012 rad, up to 540 steps) the player can reach in
    /// `speed · steps + 12`, falling back to the orbit position.
    pub fn intercept_pos(
        &mut self,
        orbit_pos: (f32, f32),
        player_cs: (f32, f32),
        spawn_tick: i32,
        centre: (f32, f32),
    ) -> (f32, f32) {
        let gap = spawn_tick - self.tick;
        if (1..=30).contains(&gap) {
            let dx = player_cs.0 - self.pos.0;
            let dy = player_cs.1 - self.pos.1;
            let inst = (dx * dx + dy * dy).sqrt() / gap as f32;
            self.speed = if self.speed <= 0.0 {
                inst
            } else {
                self.speed + (inst - self.speed) * 0.2
            };
        } else if gap != 0 {
            self.speed = 0.0;
        }
        self.tick = spawn_tick;
        self.pos = player_cs;
        if self.speed < 0.3 {
            return orbit_pos;
        }
        let rel = (orbit_pos.0 - centre.0, orbit_pos.1 - centre.1);
        let mut i = 0;
        while i <= 540 {
            let f = i as f32 * 0.012;
            let (cos, sin) = (f.cos(), f.sin());
            let cand = (
                centre.0 + rel.0 * cos - rel.1 * sin,
                centre.1 + rel.0 * sin + rel.1 * cos,
            );
            let dx = cand.0 - player_cs.0;
            let dy = cand.1 - player_cs.1;
            if (dx * dx + dy * dy).sqrt() <= self.speed * i as f32 + 12.0 {
                return cand;
            }
            i += 6;
        }
        orbit_pos
    }
}

// ---------------------------------------------------------------------
// AutoWalkController cores + the walk-target spec grammar.
// ---------------------------------------------------------------------

/// `GetContactDistForKind(kind)`: the stop-distance table.
pub fn contact_dist_for_kind(kind: &str) -> f32 {
    match kind {
        "shiori" | "eichi" | "spitem" | "shiori_avoid" | "eichi_avoid" | "spitem_avoid" => 8.0,
        "boss_keep_dist" | "boss_flee" | "boss_approach" => 0.0,
        "enemy_keep_dist" => 40.0,
        _ => 28.0,
    }
}

/// `GetLeverGachaVector()`: cycles U/R/D/L every 3 logic frames.
pub fn lever_gacha_vector(logic_frame: i64) -> (f32, f32) {
    match (logic_frame / 3) % 4 {
        0 => (0.0, 1.0),
        1 => (1.0, 0.0),
        2 => (0.0, -1.0),
        _ => (-1.0, 0.0),
    }
}

/// A handcuff as the spec resolver reads it.
#[derive(Debug, Clone)]
pub struct HandcuffView {
    pub defined: bool,
    pub state_empty: bool,
    pub circle: i32,
    pub parent: i32,
    /// The handcuff's `Dir` (parent-centre direction).
    pub dir: (f32, f32),
}

/// The geometry/anchor surface `TryResolveAutoWalkTarget`
/// reads.
pub trait SpecGeom {
    /// `Save.p.handcuffs[idx]`, or None when absent.
    fn handcuff(&self, idx: usize) -> Option<HandcuffView>;
    /// The loop-5 Koharu handcuff's index, if any.
    fn koharu_handcuff(&self) -> Option<usize>;
    /// `FieldGeom.Offset(circle)`.
    fn circle_offset(&self, circle: i32) -> i32;
    /// `FieldGeom.IsPresent(circle)`.
    fn circle_present(&self, circle: i32) -> bool;
    /// `FieldGeom.CircleCenter(circle)`.
    fn circle_center(&self, circle: i32) -> (f32, f32);
    /// `FieldGeom.Dir(circle)`.
    fn circle_dir(&self, circle: i32) -> (f32, f32);
    /// `FieldGeom.RadiusOf(circle)`.
    fn circle_radius(&self, circle: i32) -> f32;
    /// `FieldGeom.Neck(circle)`.
    fn circle_neck(&self, circle: i32) -> (f32, f32);
    /// `Cal.p.GetPullAnchorPosCs(handcuff idx)`.
    fn pull_anchor_pos(&self, idx: usize) -> (f32, f32);
    /// `Cal.p.GetPullAnchorHomeBCs(handcuff idx)`.
    fn pull_anchor_home_b(&self, idx: usize) -> (f32, f32);
    /// `F.IsHoldingPullAnchorOf(handcuff idx)`.
    fn holding_pull_anchor(&self, idx: usize) -> bool;
    /// `FieldGeom.ApplyY(y)`.
    fn apply_y(&self, y: f32) -> f32;
}

fn round_to_int(v: f32) -> i32 {
    v.round_ties_even() as i32
}

/// `TryResolveAutoWalkTarget(spec)`: resolves the target spec
/// grammar — `xy:x,y`, `pull_a[:h]`, `pull_b[:h]`, `lock:h`,
/// `pull:h`, `koharu`, `circle_center:c`, `circle_far:c`,
/// `circle_near:c`, `neck:c` — to integer field coordinates.
/// Handcuff indices run 0–14, circles 0–16.
pub fn resolve_auto_walk_target(g: &dyn SpecGeom, spec: &str) -> Option<(i32, i32)> {
    if spec.is_empty() {
        return None;
    }
    let (head, rest) = match spec.find(':') {
        Some(n) => (&spec[..n], &spec[n + 1..]),
        None => (spec, ""),
    };
    let pos: (f32, f32) = match head {
        "xy" => {
            let parts: Vec<&str> = rest.split(',').collect();
            if parts.len() != 2 {
                return None;
            }
            let x: i32 = parts[0].parse().ok()?;
            let y: i32 = parts[1].parse().ok()?;
            return Some((x, y));
        }
        "pull_a" | "pull_b" => {
            let idx: i32 = if rest.is_empty() {
                0
            } else {
                rest.parse().ok()?
            };
            if !(0..14).contains(&idx) {
                return None;
            }
            let hc = g.handcuff(idx as usize)?;
            if !hc.defined || hc.state_empty {
                return None;
            }
            if head == "pull_b" {
                if g.circle_offset(hc.circle) <= 0 {
                    return None;
                }
                g.pull_anchor_home_b(idx as usize)
            } else {
                g.pull_anchor_pos(idx as usize)
            }
        }
        "lock" => {
            let idx: i32 = rest.parse().ok()?;
            if !(0..14).contains(&idx) {
                return None;
            }
            let hc = g.handcuff(idx as usize)?;
            if !hc.defined {
                return None;
            }
            g.pull_anchor_pos(idx as usize)
        }
        "pull" | "koharu" => {
            let idx: usize = if head == "koharu" {
                g.koharu_handcuff()?
            } else {
                let parsed: i32 = rest.parse().ok()?;
                if !(0..14).contains(&parsed) {
                    return None;
                }
                parsed as usize
            };
            let hc = g.handcuff(idx)?;
            if !hc.defined || !g.circle_present(hc.parent) {
                return None;
            }
            if g.holding_pull_anchor(idx) {
                let centre = g.circle_center(hc.parent);
                let reach = g.circle_radius(hc.parent) - 30.0;
                (centre.0 - hc.dir.0 * reach, centre.1 - hc.dir.1 * reach)
            } else {
                g.pull_anchor_pos(idx)
            }
        }
        "circle_center" | "circle_far" | "circle_near" | "neck" => {
            let idx: i32 = rest.parse().ok()?;
            if !(0..16).contains(&idx) || !g.circle_present(idx) {
                return None;
            }
            let centre = g.circle_center(idx);
            match head {
                "circle_center" => centre,
                "circle_far" => {
                    let dir = g.circle_dir(idx);
                    let reach = g.circle_radius(idx) - 30.0;
                    (centre.0 + dir.0 * reach, centre.1 + dir.1 * reach)
                }
                "circle_near" => {
                    let dir = g.circle_dir(idx);
                    let reach = g.circle_radius(idx) - 30.0;
                    (centre.0 - dir.0 * reach, centre.1 - dir.1 * reach)
                }
                _ => g.circle_neck(idx),
            }
        }
        _ => return None,
    };
    Some((round_to_int(pos.0), round_to_int(g.apply_y(pos.1))))
}
