//! wave/1 — encounter/wave-as-data (Pure Onyx audit lane B3).
//! Zero-dependency. Content-neutral: factions/roles/flags are opaque names
//! declared inside the record itself; no estate or reference content is baked in.
//!
//! Measured field architecture carried over (mechanism only):
//! - waves config = one default wave + extra waves
//! - a wave record carries boolean fields: is-boss, first-wave,
//!   boss-first-wave, process-default-wave-as-well
//! - waves reference *compositions* (faction/role/count mixes) resolved at
//!   spawn time, never placed instances
//! - arena blockers: zone extents + offscreen spawn distance
//! - progression conditions share one base: enemy-count / wave-number /
//!   mission-flag
//! - three entry shapes are configurations of this one record:
//!   fielded-enemies-as-first-wave, pure wave mode, infinite/max-wave survival

use std::collections::BTreeSet;
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode { Fielded, Waves, Survival }
impl Mode {
    pub fn as_str(&self) -> &'static str { match self { Mode::Fielded => "fielded", Mode::Waves => "waves", Mode::Survival => "survival" } }
    fn parse(s: &str) -> Option<Mode> { match s { "fielded" => Some(Mode::Fielded), "waves" => Some(Mode::Waves), "survival" => Some(Mode::Survival), _ => None } }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompEntry { pub faction: String, pub role: String, pub count: u32 }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wave {
    pub is_boss: bool,
    pub first_wave: bool,
    pub boss_first_wave: bool,
    pub process_default_wave_as_well: bool,
    pub composition: Vec<CompEntry>,
    pub set_flags: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CondKind { EnemyCount, WaveNumber, MissionFlag }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Condition {
    pub kind: CondKind,
    pub op: String,      // ">=", "<=", "==" (numeric kinds); "set" (mission-flag)
    pub value: i64,      // numeric kinds
    pub flag: String,    // mission-flag kind
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Encounter {
    pub name: String,
    pub seed: u64,
    pub seed_name: String,
    pub mode: Mode,
    pub max_wave: Option<u32>, // survival only
    pub zone_min: i64,
    pub zone_max: i64,
    pub offscreen_distance: i64,
    pub roles: Vec<(String, String)>, // (faction, role) roster
    pub flags: Vec<String>,           // declared mission flags
    pub default_wave: Option<Wave>,
    pub extra_waves: Vec<Wave>,
    pub gates: Vec<Condition>, // all must hold for the arena gate to open
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);
impl fmt::Display for Error { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, "{}", self.0) } }
impl std::error::Error for Error {}
fn err<T>(m: impl Into<String>) -> Result<T, Error> { Err(Error(m.into())) }

// ---------- deterministic RNG: SplitMix64 ----------
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: u64) -> u64 { if n == 0 { 0 } else { self.next() % n } }
}

// ---------- parsing ----------
fn kv(line: &str) -> Vec<&str> { line.split_whitespace().collect() }

pub fn parse(text: &str) -> Result<Encounter, Error> {
    let mut lines = text.lines();
    if lines.next() != Some("wave/1") { return err("missing 'wave/1' header"); }
    let mut e = Encounter {
        name: String::new(), seed: 0, seed_name: String::new(), mode: Mode::Waves,
        max_wave: None, zone_min: 0, zone_max: 0, offscreen_distance: 0,
        roles: Vec::new(), flags: Vec::new(), default_wave: None, extra_waves: Vec::new(), gates: Vec::new(),
    };
    let mut cur: Option<(bool, Wave)> = None; // (is_default, wave)
    for raw in lines {
        let line = raw.trim_end();
        if line.is_empty() { return err("blank line is not canonical"); }
        let t = kv(line);
        match t[0] {
            "name" if t.len() == 2 => e.name = t[1].into(),
            "seed" if t.len() == 3 => { e.seed_name = t[1].into(); e.seed = t[2].parse().map_err(|_| Error("bad seed value".into()))?; }
            "mode" if t.len() == 2 => e.mode = Mode::parse(t[1]).ok_or_else(|| Error(format!("unknown mode '{}'", t[1])))?,
            "max-wave" if t.len() == 2 => e.max_wave = Some(t[1].parse().map_err(|_| Error("bad max-wave".into()))?),
            "zone" if t.len() == 3 => { e.zone_min = t[1].parse().map_err(|_| Error("bad zone".into()))?; e.zone_max = t[2].parse().map_err(|_| Error("bad zone".into()))?; }
            "offscreen-distance" if t.len() == 2 => e.offscreen_distance = t[1].parse().map_err(|_| Error("bad offscreen-distance".into()))?,
            "role" if t.len() == 3 => e.roles.push((t[1].into(), t[2].into())),
            "flag" if t.len() == 2 => e.flags.push(t[1].into()),
            "default-wave" | "wave" if cur.is_none() => {
                let mut w = Wave::default();
                for p in &t[1..] {
                    let (k, v) = p.split_once('=').ok_or_else(|| Error(format!("bad wave field '{}'", p)))?;
                    let b = match v { "true" => true, "false" => false, _ => return err(format!("bad boolean in '{}'", p)) };
                    match k { "boss" => w.is_boss = b, "first" => w.first_wave = b, "boss-first" => w.boss_first_wave = b, "process-default" => w.process_default_wave_as_well = b, _ => return err(format!("unknown wave field '{}'", k)) }
                }
                cur = Some((t[0] == "default-wave", w));
            }
            "comp" if t.len() == 4 && cur.is_some() => {
                let c: u32 = t[3].parse().map_err(|_| Error("bad comp count".into()))?;
                cur.as_mut().unwrap().1.composition.push(CompEntry { faction: t[1].into(), role: t[2].into(), count: c });
            }
            "set-flag" if t.len() == 2 && cur.is_some() => cur.as_mut().unwrap().1.set_flags.push(t[1].into()),
            "end" if t.len() == 1 && cur.is_some() => {
                let (is_def, w) = cur.take().unwrap();
                if is_def { if e.default_wave.is_some() { return err("duplicate default-wave"); } e.default_wave = Some(w); } else { e.extra_waves.push(w); }
            }
            "gate" if cur.is_none() => e.gates.push(parse_condition(&t)?),
            _ => return err(format!("unparseable line: '{}'", line)),
        }
    }
    if cur.is_some() { return err("unterminated wave block"); }
    if e.name.is_empty() { return err("missing name"); }
    Ok(e)
}

fn parse_condition(t: &[&str]) -> Result<Condition, Error> {
    match t.get(1).copied() {
        Some("enemy-count") | Some("wave-number") if t.len() == 4 => Ok(Condition {
            kind: if t[1] == "enemy-count" { CondKind::EnemyCount } else { CondKind::WaveNumber },
            op: t[2].into(), value: t[3].parse().map_err(|_| Error("bad condition value".into()))?, flag: String::new() }),
        Some("mission-flag") if t.len() == 4 && t[3] == "set" => Ok(Condition {
            kind: CondKind::MissionFlag, op: "set".into(), value: 0, flag: t[2].into() }),
        _ => err(format!("bad gate condition: '{}'", t.join(" "))),
    }
}

// ---------- canonical serialization ----------
fn wave_block(head: &str, w: &Wave, out: &mut String) {
    out.push_str(&format!("{} boss={} first={} boss-first={} process-default={}\n", head, w.is_boss, w.first_wave, w.boss_first_wave, w.process_default_wave_as_well));
    for c in &w.composition { out.push_str(&format!("comp {} {} {}\n", c.faction, c.role, c.count)); }
    for f in &w.set_flags { out.push_str(&format!("set-flag {}\n", f)); }
    out.push_str("end\n");
}
impl Encounter {
    pub fn to_canonical(&self) -> String {
        let mut s = String::from("wave/1\n");
        s.push_str(&format!("name {}\n", self.name));
        s.push_str(&format!("seed {} {}\n", self.seed_name, self.seed));
        s.push_str(&format!("mode {}\n", self.mode.as_str()));
        if let Some(m) = self.max_wave { s.push_str(&format!("max-wave {}\n", m)); }
        s.push_str(&format!("zone {} {}\n", self.zone_min, self.zone_max));
        s.push_str(&format!("offscreen-distance {}\n", self.offscreen_distance));
        for (f, r) in &self.roles { s.push_str(&format!("role {} {}\n", f, r)); }
        for f in &self.flags { s.push_str(&format!("flag {}\n", f)); }
        if let Some(w) = &self.default_wave { wave_block("default-wave", w, &mut s); }
        for w in &self.extra_waves { wave_block("wave", w, &mut s); }
        for g in &self.gates {
            match g.kind {
                CondKind::EnemyCount => s.push_str(&format!("gate enemy-count {} {}\n", g.op, g.value)),
                CondKind::WaveNumber => s.push_str(&format!("gate wave-number {} {}\n", g.op, g.value)),
                CondKind::MissionFlag => s.push_str(&format!("gate mission-flag {} set\n", g.flag)),
            }
        }
        s
    }

    /// Effective wave sequence (index 0 = wave 1).
    /// The default wave is wave 1 unless an extra wave is marked first-wave:
    /// then that wave leads, and if it also has process-default=true the
    /// default wave's composition is merged ahead of its own.
    pub fn effective_waves(&self) -> Vec<Wave> {
        let mut out: Vec<Wave> = Vec::new();
        let first_idx = self.extra_waves.iter().position(|w| w.first_wave);
        match (self.default_wave.clone(), first_idx) {
            (Some(d), Some(i)) => {
                let mut lead = self.extra_waves[i].clone();
                if lead.process_default_wave_as_well {
                    let mut comp = d.composition.clone();
                    comp.extend(lead.composition.clone());
                    lead.composition = comp;
                    lead.set_flags.splice(0..0, d.set_flags.clone());
                }
                out.push(lead);
                for (j, w) in self.extra_waves.iter().enumerate() { if j != i { out.push(w.clone()); } }
            }
            (Some(d), None) => { out.push(d); out.extend(self.extra_waves.iter().cloned()); }
            (None, _) => out.extend(self.extra_waves.iter().cloned()),
        }
        out
    }

    pub fn validate(&self) -> Result<(), Error> {
        if self.zone_min >= self.zone_max { return err("zone extents empty or inverted"); }
        if self.offscreen_distance <= 0 { return err("offscreen-distance must be positive"); }
        let roster: BTreeSet<(&str, &str)> = self.roles.iter().map(|(f, r)| (f.as_str(), r.as_str())).collect();
        if roster.len() != self.roles.len() { return err("duplicate role in roster"); }
        let declared: BTreeSet<&str> = self.flags.iter().map(|s| s.as_str()).collect();
        let all_waves: Vec<&Wave> = self.default_wave.iter().chain(self.extra_waves.iter()).collect();
        for w in &all_waves {
            for c in &w.composition {
                if c.count == 0 { return err(format!("composition entry with zero count: {}/{}", c.faction, c.role)); }
                if !roster.contains(&(c.faction.as_str(), c.role.as_str())) {
                    return err(format!("composition references unknown role '{}/{}'", c.faction, c.role));
                }
            }
            for f in &w.set_flags { if !declared.contains(f.as_str()) { return err(format!("wave sets undefined mission flag '{}'", f)); } }
            if w.boss_first_wave && !w.is_boss { return err("boss-first wave must also carry boss=true"); }
        }
        if self.extra_waves.iter().filter(|w| w.first_wave).count() > 1 { return err("more than one first-wave"); }
        if self.extra_waves.iter().filter(|w| w.boss_first_wave).count() > 1 { return err("more than one boss-first wave"); }
        if let Some(w) = self.extra_waves.iter().find(|w| w.boss_first_wave) {
            if !w.first_wave { return err("boss-first wave must be the first wave"); }
            let _ = w;
        }
        for g in &self.gates {
            if g.kind == CondKind::MissionFlag && !declared.contains(g.flag.as_str()) {
                return err(format!("condition references undefined mission flag '{}'", g.flag));
            }
            if g.kind != CondKind::MissionFlag && !matches!(g.op.as_str(), ">=" | "<=" | "==") {
                return err(format!("bad condition operator '{}'", g.op));
            }
        }
        // Mode rules.
        let eff = self.effective_waves();
        if eff.is_empty() { return err("encounter has no waves"); }
        match self.mode {
            Mode::Fielded => {
                if self.default_wave.is_none() && !self.extra_waves.iter().any(|w| w.first_wave) {
                    return err("fielded mode needs a default wave or a first-wave (the fielded enemies)");
                }
            }
            Mode::Waves => { if self.max_wave.is_some() { return err("max-wave is a survival-only field"); } }
            Mode::Survival => {
                let m = self.max_wave.ok_or_else(|| Error("survival mode requires max-wave".into()))?;
                if m == 0 { return err("survival max-wave must be >= 1"); }
            }
        }
        // BOSS RULE (lane ruling, tested): boss=true is allowed only on the
        // FINAL effective wave — except boss-first-wave, which is its own
        // measured variant and must be effective wave 1. In survival the
        // final wave is max-wave, so a boss on any defined wave that would
        // repeat before max-wave is refused.
        let n = eff.len();
        for (i, w) in eff.iter().enumerate() {
            if w.is_boss && w.boss_first_wave {
                if i != 0 { return err("boss-first wave is not effective wave 1"); }
            } else if w.is_boss {
                match self.mode {
                    Mode::Survival => {
                        let m = self.max_wave.unwrap() as usize;
                        // a defined wave i repeats at i, i+n, i+2n, ...; it is
                        // final only if its last occurrence is max-wave.
                        let last = i + ((m - 1 - i) / n) * n;
                        if !(i < m && last == m - 1) { return err(format!("boss field on non-final wave {} in survival config (final is wave {})", i + 1, m)); }
                    }
                    _ => if i != n - 1 { return err(format!("boss field on non-final wave {} (final is wave {})", i + 1, n)); }
                }
            }
        }
        Ok(())
    }
}

// ---------- spawn resolution + simulation ----------
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spawn { pub faction: String, pub role: String, pub side: String, pub x: i64 }

/// Resolve one wave's composition into a deterministic spawn list:
/// expand counts, Fisher-Yates shuffle with the record's seeded RNG
/// (seed mixed with wave number), assign alternating offscreen sides at
/// zone edge -/+ offscreen-distance plus a seeded in-extent offset.
pub fn resolve_wave(e: &Encounter, wave_no: u32, w: &Wave) -> Vec<Spawn> {
    let mut items: Vec<(String, String)> = Vec::new();
    for c in &w.composition { for _ in 0..c.count { items.push((c.faction.clone(), c.role.clone())); } }
    let mut rng = Rng(e.seed ^ ((wave_no as u64).wrapping_mul(0xD1B54A32D192ED03)));
    for i in (1..items.len()).rev() { let j = rng.below((i + 1) as u64) as usize; items.swap(i, j); }
    let span = (e.zone_max - e.zone_min) as u64;
    items.iter().enumerate().map(|(k, (f, r))| {
        let mut r2 = Rng(rng.0 ^ (k as u64 + 1));
        let off = r2.below(span) as i64;
        if k % 2 == 0 { Spawn { faction: f.clone(), role: r.clone(), side: "left".into(), x: e.zone_min - e.offscreen_distance + off } }
        else { Spawn { faction: f.clone(), role: r.clone(), side: "right".into(), x: e.zone_max + e.offscreen_distance - off } }
    }).collect()
}

fn cond_holds(g: &Condition, defeated: i64, wave_no: i64, flags: &BTreeSet<String>) -> bool {
    match g.kind {
        CondKind::EnemyCount => cmp(defeated, &g.op, g.value),
        CondKind::WaveNumber => cmp(wave_no, &g.op, g.value),
        CondKind::MissionFlag => flags.contains(&g.flag),
    }
}
fn cmp(a: i64, op: &str, b: i64) -> bool { match op { ">=" => a >= b, "<=" => a <= b, "==" => a == b, _ => false } }

/// Deterministic encounter simulation. Every spawned enemy is defeated in
/// spawn order (the simulation's fixed policy); wave set-flags apply on
/// WaveCleared. Returns the full event trace, whose tail is the spawn census.
pub fn simulate(e: &Encounter) -> Result<Vec<String>, Error> {
    e.validate()?;
    let eff = e.effective_waves();
    let total_waves: u32 = match e.mode { Mode::Survival => e.max_wave.unwrap(), _ => eff.len() as u32 };
    let mut trace: Vec<String> = Vec::new();
    let mut flags: BTreeSet<String> = BTreeSet::new();
    let mut defeated: i64 = 0;
    trace.push(format!("enter-zone {}..{}", e.zone_min, e.zone_max));
    trace.push("blockers close".into());
    let mut census: Vec<String> = Vec::new();
    for wn in 1..=total_waves {
        let w = &eff[((wn - 1) as usize) % eff.len()];
        let spawns = resolve_wave(e, wn, w);
        trace.push(format!("wave {} spawn {} boss={}", wn, spawns.len(), w.is_boss));
        census.push(format!("wave {}", wn));
        for s in &spawns { census.push(format!("spawn {} {} {} {}", s.faction, s.role, s.side, s.x)); }
        defeated += spawns.len() as i64;
        trace.push(format!("wave {} cleared defeated={}", wn, defeated));
        for f in &w.set_flags { flags.insert(f.clone()); trace.push(format!("flag set {}", f)); }
        if e.gates.iter().all(|g| cond_holds(g, defeated, wn as i64, &flags)) {
            trace.push(format!("gates open after wave {}", wn));
            break;
        }
    }
    if !e.gates.is_empty() && !trace.iter().any(|l| l.starts_with("gates open")) {
        trace.push("gates remain closed".into());
    } else if e.gates.is_empty() {
        trace.push("gates open (no gate conditions)".into());
    }
    trace.push("blockers open".into());
    trace.extend(census);
    Ok(trace)
}

pub fn census(e: &Encounter) -> Result<String, Error> { Ok(simulate(e)?.join("\n") + "\n") }
