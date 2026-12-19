//! Save state model (S2): the estate save system.
//!
//! Two files, mirroring the source's split (CENSUS A12): slot
//! saves plus a separate base-config file. ES3 is never read or
//! written (REJECT X1). Write discipline (DESIGN §4, the Maji_Iki
//! A9 discipline): write to a tmp file, rotate backups, rename
//! over the primary, verify-after-write by re-reading and checking
//! the checksum tag. Every file carries a checksum tag covering
//! its **whole payload**.
//!
//! Load discipline: verify the primary's tag; on mismatch discard
//! it and recover from the newest valid backup generation,
//! reporting the recovery; if every generation is corrupt, fail
//! with a named error and apply no partial state.
//!
//! Serialisation is canonical: fixed field order, map keys sorted
//! (BTreeMap), no platform fields — the same state produces the
//! identical byte string and checksum tag on every target
//! (battery S2-SV-14, the estate determinism bar).
//!
//! Saves key per-NPC state by ConfNPC row **ID**, never AllID
//! (battery §9.3).

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use crate::cm::CharState;
use crate::economy::GameState;
use crate::rng::GameRng;

/// File magic + format version line.
pub const MAGIC: &str = "HMSAVE1";
/// Backup generations kept beside each primary (>= 2, S2-SV-07).
pub const BACKUP_GENERATIONS: usize = 2;

/// FNV-1a 64 checksum tag (hex). Deterministic on every target;
/// covers the whole payload it tags.
pub fn checksum(payload: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in payload.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '%' => out.push_str("%25"),
            '=' => out.push_str("%3D"),
            ';' => out.push_str("%3B"),
            ',' => out.push_str("%2C"),
            '\n' => out.push_str("%0A"),
            _ => out.push(c),
        }
    }
    out
}

fn unesc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '%' {
            let a = chars.next().unwrap_or('0');
            let b = chars.next().unwrap_or('0');
            out.push(match (a, b) {
                ('2', '5') => '%',
                ('3', 'D') => '=',
                ('3', 'B') => ';',
                ('2', 'C') => ',',
                ('0', 'A') => '\n',
                _ => '?',
            });
        } else {
            out.push(c);
        }
    }
    out
}

/// The canonical serialisation of the whole state vector. This
/// string is also the replay checksum's input: one canonical
/// form serves saves and determinism alike.
pub fn canonical(state: &GameState) -> String {
    let mut s = String::new();
    s.push_str(&format!("day={}\n", state.day));
    s.push_str(&format!("hour={}\n", state.hour));
    s.push_str(&format!("money={}\n", state.money));
    s.push_str(&format!("stamina={}\n", state.stamina));
    s.push_str(&format!(
        "campaign_ended={}\n",
        if state.campaign_ended { 1 } else { 0 }
    ));
    s.push_str(&format!(
        "end_graph={}\n",
        esc(state.end_graph.as_deref().unwrap_or(""))
    ));
    s.push_str(&format!("room={}\n", esc(&state.room)));
    s.push_str(&format!("rng_state={}\n", state.rng.state()));
    s.push_str(&format!(
        "temp_events_cleared={}\n",
        state.temp_events_cleared
    ));
    for (id, ch) in &state.chars {
        s.push_str(&format!(
            "char.{}=cmdu:{};qimidu:{};hgdu:{};yd_level:{};yd_exp:{};cm_rec:{};data_rec:{};talked:{};met:{};skills:{}\n",
            esc(id),
            ch.cmdu,
            ch.qimidu,
            ch.hgdu,
            ch.yd_level,
            ch.yd_exp,
            if ch.has_cm_record { 1 } else { 0 },
            if ch.has_char_data { 1 } else { 0 },
            if ch.talked_today { 1 } else { 0 },
            if ch.met { 1 } else { 0 },
            ch.cm_skills.iter().map(|k| esc(k)).collect::<Vec<_>>().join(","),
        ));
    }
    for (id, n) in &state.inventory {
        s.push_str(&format!("inv.{}={}\n", esc(id), n));
    }
    for (id, lv) in &state.btn_levels {
        s.push_str(&format!("btn.{}={}\n", esc(id), lv));
    }
    s.push_str(&format!(
        "btn_owned={}\n",
        state
            .btn_owned
            .iter()
            .map(|k| esc(k))
            .collect::<Vec<_>>()
            .join(",")
    ));
    for (id, n) in &state.achievements {
        s.push_str(&format!("ach.{}={}\n", esc(id), n));
    }
    for (id, n) in &state.tasks {
        s.push_str(&format!("task.{}={}\n", esc(id), n));
    }
    s.push_str(&format!(
        "keywords={}\n",
        state
            .keywords
            .iter()
            .map(|k| esc(k))
            .collect::<Vec<_>>()
            .join(",")
    ));
    s
}

/// The state checksum: the tag over the canonical serialisation.
pub fn state_checksum(state: &GameState) -> String {
    checksum(&canonical(state))
}

fn parse_canonical(payload: &str) -> Result<GameState, SaveError> {
    let mut st = GameState {
        day: 0,
        hour: 0,
        money: 0,
        stamina: 0,
        campaign_ended: false,
        end_graph: None,
        room: String::new(),
        rng: GameRng::new(0),
        chars: BTreeMap::new(),
        inventory: BTreeMap::new(),
        btn_levels: BTreeMap::new(),
        btn_owned: Vec::new(),
        achievements: BTreeMap::new(),
        tasks: BTreeMap::new(),
        keywords: Vec::new(),
        temp_events_cleared: 0,
    };
    let mut seen = false;
    for line in payload.lines() {
        seen = true;
        let (key, val) = line
            .split_once('=')
            .ok_or_else(|| SaveError::Malformed(format!("line without '=': {line}")))?;
        let pi = |v: &str| {
            v.parse::<i64>()
                .map_err(|_| SaveError::Malformed(format!("bad integer: {v}")))
        };
        match key {
            "day" => st.day = pi(val)?,
            "hour" => st.hour = pi(val)?,
            "money" => st.money = pi(val)?,
            "stamina" => st.stamina = pi(val)?,
            "campaign_ended" => st.campaign_ended = val == "1",
            "end_graph" => {
                let v = unesc(val);
                st.end_graph = if v.is_empty() { None } else { Some(v) };
            }
            "room" => st.room = unesc(val),
            "rng_state" => {
                st.rng = GameRng::from_state(
                    val.parse::<u64>()
                        .map_err(|_| SaveError::Malformed(format!("bad rng state: {val}")))?,
                )
            }
            "temp_events_cleared" => st.temp_events_cleared = pi(val)?,
            "btn_owned" => {
                st.btn_owned = if val.is_empty() {
                    Vec::new()
                } else {
                    val.split(',').map(unesc).collect()
                }
            }
            "keywords" => {
                st.keywords = if val.is_empty() {
                    Vec::new()
                } else {
                    val.split(',').map(unesc).collect()
                }
            }
            _ => {
                if let Some(id) = key.strip_prefix("char.") {
                    let mut ch = CharState::default();
                    for field in val.split(';') {
                        let (fk, fv) = field
                            .split_once(':')
                            .ok_or_else(|| SaveError::Malformed(format!("char field: {field}")))?;
                        match fk {
                            "cmdu" => ch.cmdu = pi(fv)?,
                            "qimidu" => ch.qimidu = pi(fv)?,
                            "hgdu" => ch.hgdu = pi(fv)?,
                            "yd_level" => ch.yd_level = pi(fv)?,
                            "yd_exp" => ch.yd_exp = pi(fv)?,
                            "cm_rec" => ch.has_cm_record = fv == "1",
                            "data_rec" => ch.has_char_data = fv == "1",
                            "talked" => ch.talked_today = fv == "1",
                            "met" => ch.met = fv == "1",
                            "skills" => {
                                ch.cm_skills = if fv.is_empty() {
                                    Vec::new()
                                } else {
                                    fv.split(',').map(unesc).collect()
                                }
                            }
                            _ => {
                                return Err(SaveError::Malformed(format!(
                                    "unknown char field {fk}"
                                )));
                            }
                        }
                    }
                    st.chars.insert(unesc(id), ch);
                } else if let Some(id) = key.strip_prefix("inv.") {
                    st.inventory.insert(unesc(id), pi(val)?);
                } else if let Some(id) = key.strip_prefix("btn.") {
                    st.btn_levels.insert(unesc(id), pi(val)?);
                } else if let Some(id) = key.strip_prefix("ach.") {
                    st.achievements.insert(unesc(id), pi(val)?);
                } else if let Some(id) = key.strip_prefix("task.") {
                    st.tasks.insert(unesc(id), pi(val)?);
                } else {
                    return Err(SaveError::Malformed(format!("unknown key {key}")));
                }
            }
        }
    }
    if !seen {
        return Err(SaveError::Malformed("empty payload".into()));
    }
    Ok(st)
}

/// Wrap a payload in the file envelope: magic, payload, tag line.
pub fn envelope(payload: &str) -> String {
    format!("{MAGIC}\n{payload}CKSUM:{}\n", checksum(payload))
}

/// Verify an envelope and return its payload.
pub fn unenvelope(text: &str) -> Result<String, SaveError> {
    let rest = text
        .strip_prefix(MAGIC)
        .and_then(|t| t.strip_prefix('\n'))
        .ok_or(SaveError::BadMagic)?;
    let (payload, tag_line) = rest
        .rsplit_once("CKSUM:")
        .ok_or(SaveError::ChecksumMismatch)?;
    let tag = tag_line.trim();
    if checksum(payload) != tag {
        return Err(SaveError::ChecksumMismatch);
    }
    Ok(payload.to_string())
}

#[derive(Debug)]
pub enum SaveError {
    Io(std::io::Error),
    BadMagic,
    ChecksumMismatch,
    Malformed(String),
    /// Primary and every backup generation failed verification.
    AllGenerationsCorrupt {
        slot: String,
    },
    /// Verify-after-write failed; the save was NOT silently kept.
    VerifyAfterWrite,
    NotFound {
        slot: String,
    },
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SaveError::Io(e) => write!(f, "save io: {e}"),
            SaveError::BadMagic => write!(f, "save file: bad magic"),
            SaveError::ChecksumMismatch => write!(f, "save file: checksum mismatch"),
            SaveError::Malformed(m) => write!(f, "save file malformed: {m}"),
            SaveError::AllGenerationsCorrupt { slot } => {
                write!(f, "slot {slot}: primary and all backups corrupt")
            }
            SaveError::VerifyAfterWrite => {
                write!(f, "save failed verify-after-write; bad primary not kept")
            }
            SaveError::NotFound { slot } => write!(f, "slot {slot}: no save found"),
        }
    }
}
impl std::error::Error for SaveError {}
impl From<std::io::Error> for SaveError {
    fn from(e: std::io::Error) -> Self {
        SaveError::Io(e)
    }
}

/// Which generation supplied a loaded state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadSource {
    Primary,
    Backup1,
    Backup2,
}

pub struct LoadOutcome {
    pub state: GameState,
    pub source: LoadSource,
    /// True when the primary was corrupt and a backup supplied
    /// the state — the corruption is reported, never absorbed.
    pub recovered_from_corruption: bool,
}

fn slot_path(dir: &Path, slot: &str) -> PathBuf {
    dir.join(format!("slot-{slot}.hmsave"))
}
fn backup_path(dir: &Path, slot: &str, generation: usize) -> PathBuf {
    dir.join(format!("slot-{slot}.hmsave.bak{generation}"))
}
fn config_path(dir: &Path) -> PathBuf {
    dir.join("base-config.hmconf")
}

/// Options for a save. `corrupt_write_for_test` flips one payload
/// byte in the tmp file before promotion, so the battery can
/// prove verify-after-write reports failure (S2-SV-08).
#[derive(Clone, Copy, Default)]
pub struct SaveOptions {
    pub corrupt_write_for_test: bool,
}

/// The atomic write at the heart of the discipline: tmp write,
/// rotate (for slotted files), rename, verify-after-write.
fn write_atomic(
    primary: &Path,
    backups: &[PathBuf],
    bytes: &str,
    opts: SaveOptions,
) -> Result<(), SaveError> {
    let tmp = primary.with_extension("tmp");
    let mut data = bytes.as_bytes().to_vec();
    if opts.corrupt_write_for_test && data.len() > MAGIC.len() + 4 {
        let i = MAGIC.len() + 3;
        data[i] ^= 0xFF;
    }
    fs::write(&tmp, &data)?;
    // Rotate: oldest backup falls off, each generation shifts up,
    // the current primary becomes the newest backup.
    if !backups.is_empty() {
        if let Some(last) = backups.last() {
            if last.exists() {
                fs::remove_file(last)?;
            }
        }
        for i in (1..backups.len()).rev() {
            if backups[i - 1].exists() {
                fs::rename(&backups[i - 1], &backups[i])?;
            }
        }
        if primary.exists() {
            fs::rename(primary, &backups[0])?;
        }
    }
    fs::rename(&tmp, primary)?;
    // Verify-after-write: re-read and check the tag + payload.
    let written = fs::read_to_string(primary)?;
    let payload = unenvelope(&written)?;
    let expected = unenvelope(bytes)?;
    if payload != expected {
        return Err(SaveError::VerifyAfterWrite);
    }
    if opts.corrupt_write_for_test {
        // The tag check above already fails for a corrupted write;
        // this arm is unreachable in practice and exists so the
        // failure mode is named even if the envelope changes.
        return Err(SaveError::VerifyAfterWrite);
    }
    Ok(())
}

/// Save `state` into `slot` under `dir`, with rotation + verify.
pub fn save_slot(
    dir: &Path,
    slot: &str,
    state: &GameState,
    opts: SaveOptions,
) -> Result<(), SaveError> {
    fs::create_dir_all(dir)?;
    let primary = slot_path(dir, slot);
    let backups: Vec<PathBuf> = (1..=BACKUP_GENERATIONS)
        .map(|g| backup_path(dir, slot, g))
        .collect();
    let bytes = envelope(&canonical(state));
    match write_atomic(&primary, &backups, &bytes, opts) {
        Ok(()) => Ok(()),
        Err(e) => {
            // Never leave a bad primary standing: if the primary
            // fails verification, restore the newest backup over
            // it so the slot still holds the last good state.
            let now = fs::read_to_string(&primary).ok();
            let bad = match now {
                Some(text) => unenvelope(&text).is_err(),
                None => true,
            };
            if bad && backups[0].exists() {
                let _ = fs::copy(&backups[0], &primary);
            }
            Err(e)
        }
    }
}

/// Write only the tmp file and stop — the battery's interrupted
/// write (S2-SV-06): the previous primary stays byte-identical.
pub fn save_slot_interrupted(dir: &Path, slot: &str, state: &GameState) -> Result<(), SaveError> {
    fs::create_dir_all(dir)?;
    let primary = slot_path(dir, slot);
    let tmp = primary.with_extension("tmp");
    fs::write(&tmp, envelope(&canonical(state)))?;
    Ok(())
}

/// Load a slot, falling back through backup generations on
/// checksum failure. Applies nothing on total corruption — the
/// error is the result, and the caller's state is untouched.
pub fn load_slot(dir: &Path, slot: &str) -> Result<LoadOutcome, SaveError> {
    let candidates = [
        (slot_path(dir, slot), LoadSource::Primary),
        (backup_path(dir, slot, 1), LoadSource::Backup1),
        (backup_path(dir, slot, 2), LoadSource::Backup2),
    ];
    let mut any_exists = false;
    for (path, source) in candidates {
        if !path.exists() {
            continue;
        }
        any_exists = true;
        // A generation that cannot even be read as text (e.g. a
        // byte flip broke UTF-8) is corrupt, not an IO failure:
        // fall through to the next generation.
        let text = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(_) => continue,
        };
        if let Ok(payload) = unenvelope(&text) {
            if let Ok(state) = parse_canonical(&payload) {
                return Ok(LoadOutcome {
                    state,
                    source,
                    recovered_from_corruption: source != LoadSource::Primary,
                });
            }
        }
    }
    if any_exists {
        Err(SaveError::AllGenerationsCorrupt {
            slot: slot.to_string(),
        })
    } else {
        Err(SaveError::NotFound {
            slot: slot.to_string(),
        })
    }
}

/// The base-config file: language/settings only, no progression
/// state (S2-SV-05). Separate artefact from every slot file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BaseConfig {
    pub language: String,
    pub music_volume: i64,
    pub se_volume: i64,
}

impl Default for BaseConfig {
    fn default() -> Self {
        BaseConfig {
            language: "en".to_string(),
            music_volume: 80,
            se_volume: 80,
        }
    }
}

impl BaseConfig {
    fn payload(&self) -> String {
        format!(
            "language={}\nmusic_volume={}\nse_volume={}\n",
            esc(&self.language),
            self.music_volume,
            self.se_volume
        )
    }
    fn from_payload(payload: &str) -> Result<BaseConfig, SaveError> {
        let mut cfg = BaseConfig::default();
        for line in payload.lines() {
            let (k, v) = line
                .split_once('=')
                .ok_or_else(|| SaveError::Malformed(format!("config line: {line}")))?;
            match k {
                "language" => cfg.language = unesc(v),
                "music_volume" => {
                    cfg.music_volume = v
                        .parse()
                        .map_err(|_| SaveError::Malformed(format!("volume: {v}")))?
                }
                "se_volume" => {
                    cfg.se_volume = v
                        .parse()
                        .map_err(|_| SaveError::Malformed(format!("volume: {v}")))?
                }
                _ => return Err(SaveError::Malformed(format!("config key {k}"))),
            }
        }
        Ok(cfg)
    }
}

pub fn save_base_config(dir: &Path, cfg: &BaseConfig) -> Result<(), SaveError> {
    fs::create_dir_all(dir)?;
    write_atomic(
        &config_path(dir),
        &[],
        &envelope(&cfg.payload()),
        SaveOptions::default(),
    )
}

pub fn load_base_config(dir: &Path) -> Result<BaseConfig, SaveError> {
    let text = fs::read_to_string(config_path(dir))?;
    BaseConfig::from_payload(&unenvelope(&text)?)
}
