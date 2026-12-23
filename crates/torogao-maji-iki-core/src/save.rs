//! Save/slot system (S3): estate-format saves over the censused
//! 12-category state model, implementing the A9 write discipline.
//!
//! Behaviour reproduced from the code census (code/CENSUS section
//! 5); the original `BinaryFormatter` format is NOT reproduced
//! (X2). The estate format is a deterministic binary encoding with
//! a trailing checksum tag (SHA-256 hex, the estate analogue of
//! the original's trailing Base64 MD5 tag).
//!
//! State model: the `Sys` version-index record (per-category save
//! versions + `SaveDataVer`, current data version 24), the `Pla`
//! master progress record, the ten `ArrayList` category tables
//! (Skill, Gacya, Dungeon, Story, Memories, Pass, SexRoom, Fadv,
//! Yokukaiwa, KinStock) — 12 categories in all — plus the `Run`
//! checkpoint (resumable in-progress dungeon run, version 10).
//!
//! A9 write discipline, per category file:
//! 1. serialise to `<file>.tmp`;
//! 2. rotate backups: current primary becomes `.bak`, `.bak`
//!    becomes `.bak1`, `.bak1` becomes `.bak2` (3 generations,
//!    `MaxBackups = 3`); the oldest generation is discarded;
//! 3. rename `.tmp` over the primary;
//! 4. verify-after-write: reload the primary, verify its checksum
//!    tag, and require the decoded state to equal what was written.
//!
//! Load verifies the checksum tag and, on mismatch, falls back
//! through the backup generations in order (newest first),
//! reporting which generation supplied the state. Slot folders
//! can be archived (`_Archive`, `_Archive{n}`), swapped (via a
//! `_Swap` staging folder), imported from an external folder, and
//! exported as a single GZip archive; the GZip import route is
//! provided symmetrically so an export can be restored and its
//! identity verified.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

/// Current save-data version (census: 24).
pub const SAVE_DATA_VER: u32 = 24;
/// Current Run checkpoint version (census: `RUN_DATA_VERSION = 10`).
pub const RUN_DATA_VERSION: u32 = 10;
/// Rotating backup generations kept per category file.
pub const MAX_BACKUPS: u32 = 3;

/// The 12 save categories, in census `IndexName` order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    Sys,
    Pla,
    Skill,
    Gacya,
    Dungeon,
    Story,
    Memories,
    Pass,
    SexRoom,
    Fadv,
    Yokukaiwa,
    KinStock,
}

impl Category {
    /// All 12 categories, in census order.
    pub const ALL: [Category; 12] = [
        Category::Sys,
        Category::Pla,
        Category::Skill,
        Category::Gacya,
        Category::Dungeon,
        Category::Story,
        Category::Memories,
        Category::Pass,
        Category::SexRoom,
        Category::Fadv,
        Category::Yokukaiwa,
        Category::KinStock,
    ];

    /// The census index name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Category::Sys => "Sys",
            Category::Pla => "Pla",
            Category::Skill => "Skill",
            Category::Gacya => "Gacya",
            Category::Dungeon => "Dungeon",
            Category::Story => "Story",
            Category::Memories => "Memories",
            Category::Pass => "Pass",
            Category::SexRoom => "SexRoom",
            Category::Fadv => "Fadv",
            Category::Yokukaiwa => "Yokukaiwa",
            Category::KinStock => "KinStock",
        }
    }
}

/// One persisted value in a record or a table row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Int(i64),
    Text(String),
    Flag(bool),
    List(Vec<Value>),
}

/// A named-field record (Pla master record, Sys index, Run).
pub type Record = BTreeMap<String, Value>;

/// One category's payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CategoryData {
    Record(Record),
    /// An `ArrayList`-shaped table: rows of values.
    Table(Vec<Vec<Value>>),
}

/// The full game state: 12 categories + the Run checkpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameState {
    pub categories: BTreeMap<Category, CategoryData>,
    pub run: Option<Record>,
}

impl GameState {
    /// A state with the Sys index at the current versions, an
    /// empty Pla record, empty tables, and no Run checkpoint.
    #[must_use]
    pub fn new() -> GameState {
        let mut categories: BTreeMap<Category, CategoryData> = BTreeMap::new();
        let mut sys = Record::new();
        sys.insert(
            "SaveDataVer".to_string(),
            Value::Int(i64::from(SAVE_DATA_VER)),
        );
        for cat in Category::ALL {
            sys.insert(
                format!("Save{}Ver", cat.name()),
                Value::Int(1),
            );
        }
        categories.insert(Category::Sys, CategoryData::Record(sys));
        categories.insert(Category::Pla, CategoryData::Record(Record::new()));
        for cat in Category::ALL {
            if cat != Category::Sys && cat != Category::Pla {
                categories.insert(cat, CategoryData::Table(Vec::new()));
            }
        }
        GameState {
            categories,
            run: None,
        }
    }

    /// The Pla master record, if present in record shape.
    #[must_use]
    pub fn pla(&self) -> Option<&Record> {
        match self.categories.get(&Category::Pla) {
            Some(CategoryData::Record(r)) => Some(r),
            _ => None,
        }
    }

    fn pla_int(&self, key: &str) -> i64 {
        match self.pla().and_then(|r| r.get(key)) {
            Some(Value::Int(v)) => *v,
            _ => 0,
        }
    }
}

impl Default for GameState {
    fn default() -> Self {
        Self::new()
    }
}

/// Slot summary, mirroring the census `SaveSlotInfo` fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotInfo {
    pub name: String,
    pub loop_count: i64,
    pub loop_day: i64,
    pub pla_lv: i64,
    pub inmon_lv: i64,
}

/// Which generation a load actually read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Generation {
    Primary,
    Backup(u32),
}

/// The outcome of a load: the state plus its source generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadOutcome {
    pub state: GameState,
    /// `Primary` when the primary files verified; otherwise the
    /// newest backup generation that supplied a category. When
    /// generations are mixed, this is the oldest generation used
    /// (the conservative report).
    pub recovered_from: Generation,
}

/// A save-system failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveError {
    pub message: String,
}

impl SaveError {
    fn new(message: impl Into<String>) -> SaveError {
        SaveError {
            message: message.into(),
        }
    }
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for SaveError {}

type SaveResult<T> = Result<T, SaveError>;

fn io_err(context: &str, e: &std::io::Error) -> SaveError {
    SaveError::new(format!("{context}: {e}"))
}

// ----------------------------------------------------------------
// Deterministic binary encoding (estate format "MJSAVE1").
// Layout per category file:
//   magic "MJSAVE1\0" | category name (len-prefixed) |
//   save-data version u32 | category version u32 |
//   payload (one CategoryData) |
//   checksum tag: 64 ASCII hex chars, SHA-256 of all prior bytes.
// The Run checkpoint file uses category name "Run" and the run
// version. All integers are little-endian; record keys are stored
// in BTreeMap (sorted) order, so encoding is deterministic.
// ----------------------------------------------------------------

const MAGIC: &[u8; 8] = b"MJSAVE1\0";
const TAG_LEN: usize = 64;

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    put_u32(out, u32::try_from(s.len()).unwrap_or(u32::MAX));
    out.extend_from_slice(s.as_bytes());
}

fn put_value(out: &mut Vec<u8>, v: &Value) {
    match v {
        Value::Int(i) => {
            out.push(0);
            out.extend_from_slice(&i.to_le_bytes());
        }
        Value::Text(s) => {
            out.push(1);
            put_str(out, s);
        }
        Value::Flag(b) => {
            out.push(2);
            out.push(u8::from(*b));
        }
        Value::List(items) => {
            out.push(3);
            put_u32(out, u32::try_from(items.len()).unwrap_or(u32::MAX));
            for item in items {
                put_value(out, item);
            }
        }
    }
}

fn put_data(out: &mut Vec<u8>, data: &CategoryData) {
    match data {
        CategoryData::Record(rec) => {
            out.push(0);
            put_u32(out, u32::try_from(rec.len()).unwrap_or(u32::MAX));
            for (k, v) in rec {
                put_str(out, k);
                put_value(out, v);
            }
        }
        CategoryData::Table(rows) => {
            out.push(1);
            put_u32(out, u32::try_from(rows.len()).unwrap_or(u32::MAX));
            for row in rows {
                put_u32(out, u32::try_from(row.len()).unwrap_or(u32::MAX));
                for v in row {
                    put_value(out, v);
                }
            }
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> SaveResult<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or_else(|| SaveError::new("length overflow"))?;
        let slice = self
            .bytes
            .get(self.pos..end)
            .ok_or_else(|| SaveError::new("unexpected end of save data"))?;
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> SaveResult<u8> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> SaveResult<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn i64(&mut self) -> SaveResult<i64> {
        let b = self.take(8)?;
        Ok(i64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn string(&mut self) -> SaveResult<String> {
        let n = self.u32()? as usize;
        let bytes = self.take(n)?;
        String::from_utf8(bytes.to_vec())
            .map_err(|e| SaveError::new(format!("invalid UTF-8 in save data: {e}")))
    }

    fn value(&mut self) -> SaveResult<Value> {
        match self.u8()? {
            0 => Ok(Value::Int(self.i64()?)),
            1 => Ok(Value::Text(self.string()?)),
            2 => Ok(Value::Flag(self.u8()? != 0)),
            3 => {
                let n = self.u32()? as usize;
                let mut items = Vec::with_capacity(n.min(1 << 20));
                for _ in 0..n {
                    items.push(self.value()?);
                }
                Ok(Value::List(items))
            }
            tag => Err(SaveError::new(format!("unknown value tag {tag}"))),
        }
    }

    fn data(&mut self) -> SaveResult<CategoryData> {
        match self.u8()? {
            0 => {
                let n = self.u32()? as usize;
                let mut rec = Record::new();
                for _ in 0..n {
                    let k = self.string()?;
                    let v = self.value()?;
                    rec.insert(k, v);
                }
                Ok(CategoryData::Record(rec))
            }
            1 => {
                let n = self.u32()? as usize;
                let mut rows = Vec::with_capacity(n.min(1 << 20));
                for _ in 0..n {
                    let m = self.u32()? as usize;
                    let mut row = Vec::with_capacity(m.min(1 << 20));
                    for _ in 0..m {
                        row.push(self.value()?);
                    }
                    rows.push(row);
                }
                Ok(CategoryData::Table(rows))
            }
            tag => Err(SaveError::new(format!("unknown category-data tag {tag}"))),
        }
    }
}

/// Serialise one named payload with its checksum tag appended.
/// `save_ver` is the save-data version stamped into the file:
/// the writing state's own `SaveDataVer` (24 for a baseline
/// state, 42 after the 0.551 migration in `save0551`).
fn encode_file(name: &str, save_ver: u32, version: u32, data: &CategoryData) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    put_str(&mut out, name);
    put_u32(&mut out, save_ver);
    put_u32(&mut out, version);
    put_data(&mut out, data);
    let tag = sha256_hex(&out);
    out.extend_from_slice(tag.as_bytes());
    out
}

/// Verify the trailing checksum tag and decode the payload.
fn decode_file(bytes: &[u8], expect_name: &str) -> SaveResult<(u32, CategoryData)> {
    if bytes.len() < TAG_LEN + MAGIC.len() {
        return Err(SaveError::new("save file too short"));
    }
    let (body, tag) = bytes.split_at(bytes.len() - TAG_LEN);
    let tag_str = std::str::from_utf8(tag)
        .map_err(|_| SaveError::new("checksum tag is not ASCII"))?;
    if sha256_hex(body) != tag_str {
        return Err(SaveError::new(format!(
            "checksum mismatch for {expect_name}"
        )));
    }
    let mut r = Reader { bytes: body, pos: 0 };
    if r.take(MAGIC.len())? != MAGIC {
        return Err(SaveError::new("bad magic"));
    }
    let name = r.string()?;
    if name != expect_name {
        return Err(SaveError::new(format!(
            "category name {name:?} != expected {expect_name:?}"
        )));
    }
    let _save_data_ver = r.u32()?;
    let version = r.u32()?;
    let data = r.data()?;
    if r.pos != body.len() {
        return Err(SaveError::new("trailing bytes in save file"));
    }
    Ok((version, data))
}

/// Encode one category payload without the file framing
/// (the estate `MJSAVE1` payload encoding). Used by
/// `save0551` for the replay start-state blob sections.
pub(crate) fn encode_category_data(data: &CategoryData) -> Vec<u8> {
    let mut out = Vec::new();
    put_data(&mut out, data);
    out
}

/// Decode one category payload produced by
/// [`encode_category_data`]; trailing bytes are an error.
pub(crate) fn decode_category_data(bytes: &[u8]) -> SaveResult<CategoryData> {
    let mut r = Reader { bytes, pos: 0 };
    let data = r.data()?;
    if r.pos != bytes.len() {
        return Err(SaveError::new("trailing bytes in category data"));
    }
    Ok(data)
}

// ----------------------------------------------------------------
// File naming, mirroring the census shapes:
//   Sys index:            Sys.dat
//   per category:         <Name>{SaveDataVer}_{Save<Name>Ver}.dat
//   Run checkpoint:       Run.dat
//   temp / backups:       + ".tmp" / ".bak" / ".bak1" / ".bak2"
// ----------------------------------------------------------------

fn category_version(state: &GameState, cat: Category) -> u32 {
    if let Some(CategoryData::Record(sys)) = state.categories.get(&Category::Sys) {
        if let Some(Value::Int(v)) = sys.get(&format!("Save{}Ver", cat.name())) {
            return u32::try_from(*v).unwrap_or(1);
        }
    }
    1
}

/// The save-data version a state writes under: its Sys
/// `SaveDataVer` field, falling back to the baseline
/// [`SAVE_DATA_VER`] when the field is absent or malformed.
fn state_save_data_ver(state: &GameState) -> u32 {
    if let Some(CategoryData::Record(sys)) = state.categories.get(&Category::Sys) {
        if let Some(Value::Int(v)) = sys.get("SaveDataVer") {
            return u32::try_from(*v).unwrap_or(SAVE_DATA_VER);
        }
    }
    SAVE_DATA_VER
}

fn category_file_name(state: &GameState, cat: Category) -> String {
    if cat == Category::Sys {
        return "Sys.dat".to_string();
    }
    format!(
        "{}{}_{}.dat",
        cat.name(),
        state_save_data_ver(state),
        category_version(state, cat)
    )
}

const RUN_FILE: &str = "Run.dat";

fn backup_path(path: &Path, generation: u32) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    if generation == 0 {
        s.push(".bak");
    } else {
        s.push(format!(".bak{generation}"));
    }
    PathBuf::from(s)
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".tmp");
    PathBuf::from(s)
}

/// Write one category file under the A9 discipline and verify it
/// by reloading; the verified decode must equal the input.
fn write_category_file(dir: &Path, file_name: &str, bytes: &[u8]) -> SaveResult<()> {
    let primary = dir.join(file_name);
    let tmp = tmp_path(&primary);
    fs::write(&tmp, bytes).map_err(|e| io_err("write tmp", &e))?;
    // Rotate: .bak1 -> .bak2 (discarding the old .bak2), .bak ->
    // .bak1, primary -> .bak.
    let bak2 = backup_path(&primary, 2);
    if bak2.exists() {
        fs::remove_file(&bak2).map_err(|e| io_err("discard oldest backup", &e))?;
    }
    let bak1 = backup_path(&primary, 1);
    if bak1.exists() {
        fs::rename(&bak1, &bak2).map_err(|e| io_err("rotate bak1", &e))?;
    }
    let bak = backup_path(&primary, 0);
    if bak.exists() {
        fs::rename(&bak, &bak1).map_err(|e| io_err("rotate bak", &e))?;
    }
    if primary.exists() {
        fs::rename(&primary, &bak).map_err(|e| io_err("rotate primary", &e))?;
    }
    fs::rename(&tmp, &primary).map_err(|e| io_err("promote tmp", &e))?;
    // Verify-after-write: the bytes on disk must be the bytes
    // written (the tag check itself runs in decode on load).
    let on_disk = fs::read(&primary).map_err(|e| io_err("verify read", &e))?;
    if on_disk != bytes {
        return Err(SaveError::new(format!(
            "verify-after-write failed for {file_name}"
        )));
    }
    Ok(())
}

/// Write the full state into a slot directory (created if
/// needed). Every category file goes through the A9 discipline;
/// after all writes, the slot is reloaded and must decode to
/// exactly the state written.
pub fn write_save(dir: &Path, state: &GameState) -> SaveResult<()> {
    fs::create_dir_all(dir).map_err(|e| io_err("create slot dir", &e))?;
    let save_ver = state_save_data_ver(state);
    for cat in Category::ALL {
        let data = state.categories.get(&cat).ok_or_else(|| {
            SaveError::new(format!("state is missing category {}", cat.name()))
        })?;
        let bytes = encode_file(cat.name(), save_ver, category_version(state, cat), data);
        write_category_file(dir, &category_file_name(state, cat), &bytes)?;
        // Per-file verify-after-write by reload + decode + equality.
        let outcome = read_category(dir, cat, &category_file_name(state, cat))?;
        if outcome.1 != *data {
            return Err(SaveError::new(format!(
                "verify-after-write decode mismatch for {}",
                cat.name()
            )));
        }
    }
    match &state.run {
        Some(run) => {
            let data = CategoryData::Record(run.clone());
            let bytes = encode_file("Run", save_ver, RUN_DATA_VERSION, &data);
            write_category_file(dir, RUN_FILE, &bytes)?;
        }
        None => {
            let run_path = dir.join(RUN_FILE);
            if run_path.exists() {
                fs::remove_file(&run_path).map_err(|e| io_err("clear run", &e))?;
            }
        }
    }
    // Whole-slot verify-after-write.
    let loaded = load_save(dir)?;
    if loaded.state != *state {
        return Err(SaveError::new(
            "verify-after-write: reloaded slot differs from written state",
        ));
    }
    Ok(())
}

/// Read one category from a specific generation path; the
/// generation file must verify and decode.
fn read_category_at(path: &Path, cat: Category) -> SaveResult<(u32, CategoryData)> {
    let bytes = fs::read(path).map_err(|e| io_err("read category", &e))?;
    decode_file(&bytes, cat.name())
}

fn read_category(dir: &Path, cat: Category, file_name: &str) -> SaveResult<(u32, CategoryData)> {
    read_category_at(&dir.join(file_name), cat)
}

/// Candidate file names for a category in a slot: the Sys file,
/// or any `<Name>{ver}_{catver}.dat` present. Versions are read
/// from the file itself, so discovery is by prefix scan.
fn find_category_file(dir: &Path, cat: Category) -> SaveResult<String> {
    if cat == Category::Sys {
        return Ok("Sys.dat".to_string());
    }
    let prefix = format!("{}_", cat.name());
    let prefix2 = cat.name().to_string();
    let mut names: Vec<String> = Vec::new();
    let entries = fs::read_dir(dir).map_err(|e| io_err("scan slot dir", &e))?;
    for entry in entries {
        let entry = entry.map_err(|e| io_err("scan slot dir", &e))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".dat")
            && (name.starts_with(&prefix)
                || (name.starts_with(&prefix2)
                    && name[prefix2.len()..].starts_with(|c: char| c.is_ascii_digit())))
        {
            names.push(name);
        }
    }
    names.sort();
    names
        .into_iter()
        .next()
        .ok_or_else(|| SaveError::new(format!("no save file for category {}", cat.name())))
}

/// Load a slot, falling back through backup generations per
/// category when a generation fails verification.
pub fn load_save(dir: &Path) -> SaveResult<LoadOutcome> {
    let mut categories: BTreeMap<Category, CategoryData> = BTreeMap::new();
    let mut worst = Generation::Primary;
    let mut note = |g: Generation| {
        worst = match (worst, g) {
            (Generation::Backup(a), Generation::Backup(b)) => Generation::Backup(a.max(b)),
            (Generation::Backup(a), Generation::Primary) => Generation::Backup(a),
            (Generation::Primary, other) => other,
        };
    };
    // Sys first: it carries the versions that name the other files.
    let (sys, sys_gen) = load_category_with_fallback(dir, Category::Sys)?;
    note(sys_gen);
    categories.insert(Category::Sys, sys);
    let probe = GameState {
        categories: categories.clone(),
        run: None,
    };
    for cat in Category::ALL {
        if cat == Category::Sys {
            continue;
        }
        let file_name = category_file_name(&probe, cat);
        let (data, generation) = load_category_file_with_fallback(dir, cat, &file_name)?;
        note(generation);
        categories.insert(cat, data);
    }
    // Run checkpoint: present only mid-run. It falls back
    // through its backup generations like every category; a Run
    // that fails in all generations is discarded (the census
    // consistency rule discards invalid checkpoints) rather than
    // failing the whole load.
    let (run, run_gen) = load_run(dir);
    if let Some(g) = run_gen {
        note(g);
    }
    Ok(LoadOutcome {
        state: GameState {
            categories,
            run,
        },
        recovered_from: worst,
    })
}

fn load_run(dir: &Path) -> (Option<Record>, Option<Generation>) {
    let primary = dir.join(RUN_FILE);
    let mut candidates = vec![(primary.clone(), Generation::Primary)];
    for generation in 0..MAX_BACKUPS {
        candidates.push((backup_path(&primary, generation), Generation::Backup(generation)));
    }
    for (path, generation) in candidates {
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        if let Ok((_, CategoryData::Record(rec))) = decode_file(&bytes, "Run") {
            return (Some(rec), Some(generation));
        }
    }
    (None, None)
}

fn load_category_with_fallback(
    dir: &Path,
    cat: Category,
) -> SaveResult<(CategoryData, Generation)> {
    let file_name = find_category_file(dir, cat)?;
    load_category_file_with_fallback(dir, cat, &file_name)
}

fn load_category_file_with_fallback(
    dir: &Path,
    cat: Category,
    file_name: &str,
) -> SaveResult<(CategoryData, Generation)> {
    let primary = dir.join(file_name);
    if let Ok((_, data)) = read_category_at(&primary, cat) {
        return Ok((data, Generation::Primary));
    }
    for generation in 0..MAX_BACKUPS {
        let path = backup_path(&primary, generation);
        if let Ok((_, data)) = read_category_at(&path, cat) {
            return Ok((data, Generation::Backup(generation)));
        }
    }
    Err(SaveError::new(format!(
        "category {} failed verification in the primary and all {MAX_BACKUPS} backup generations",
        cat.name()
    )))
}

/// Summarise a slot folder for slot listings.
pub fn slot_info(dir: &Path) -> SaveResult<SlotInfo> {
    let outcome = load_save(dir)?;
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(SlotInfo {
        name,
        loop_count: outcome.state.pla_int("loop_counter"),
        loop_day: outcome.state.pla_int("loop_day"),
        pla_lv: outcome.state.pla_int("Lv"),
        inmon_lv: outcome.state.pla_int("Inmon_Lv"),
    })
}

/// Enumerate slot folders directly under a root, with summaries.
pub fn list_slots(root: &Path) -> SaveResult<Vec<SlotInfo>> {
    let mut out = Vec::new();
    if !root.exists() {
        return Ok(out);
    }
    let entries = fs::read_dir(root).map_err(|e| io_err("list slots", &e))?;
    for entry in entries {
        let entry = entry.map_err(|e| io_err("list slots", &e))?;
        let path = entry.path();
        if path.is_dir() && path.join("Sys.dat").exists() {
            out.push(slot_info(&path)?);
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

fn copy_dir(src: &Path, dst: &Path) -> SaveResult<()> {
    fs::create_dir_all(dst).map_err(|e| io_err("create dir", &e))?;
    let entries = fs::read_dir(src).map_err(|e| io_err("read dir", &e))?;
    for entry in entries {
        let entry = entry.map_err(|e| io_err("read dir", &e))?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir(&from, &to)?;
        } else {
            fs::copy(&from, &to).map_err(|e| io_err("copy file", &e))?;
        }
    }
    Ok(())
}

/// Archive a slot: copy it beside itself as `<name>_Archive`, or
/// `<name>_Archive{n}` (smallest free n >= 2) when taken.
pub fn archive_slot(slot: &Path) -> SaveResult<PathBuf> {
    let parent = slot.parent().ok_or_else(|| SaveError::new("slot has no parent"))?;
    let base = slot
        .file_name()
        .ok_or_else(|| SaveError::new("slot has no name"))?
        .to_string_lossy()
        .into_owned();
    let mut candidate = parent.join(format!("{base}_Archive"));
    let mut n = 2;
    while candidate.exists() {
        candidate = parent.join(format!("{base}_Archive{n}"));
        n += 1;
    }
    copy_dir(slot, &candidate)?;
    Ok(candidate)
}

/// Swap the contents of two slot folders via a `_Swap` staging
/// folder beside them (removed on success).
pub fn swap_slots(a: &Path, b: &Path) -> SaveResult<()> {
    let parent = a.parent().ok_or_else(|| SaveError::new("slot has no parent"))?;
    let staging = parent.join("_Swap");
    if staging.exists() {
        return Err(SaveError::new("_Swap staging folder already exists"));
    }
    copy_dir(a, &staging)?;
    remove_dir_all(a)?;
    copy_dir(b, a)?;
    remove_dir_all(b)?;
    copy_dir(&staging, b)?;
    remove_dir_all(&staging)?;
    Ok(())
}

fn remove_dir_all(path: &Path) -> SaveResult<()> {
    fs::remove_dir_all(path).map_err(|e| io_err("remove dir", &e))
}

/// Import a slot from an external folder into a destination
/// slot folder (which must not already hold a save).
pub fn import_slot(external: &Path, dest: &Path) -> SaveResult<()> {
    if dest.join("Sys.dat").exists() {
        return Err(SaveError::new("destination slot already holds a save"));
    }
    copy_dir(external, dest)?;
    // The import must verify as a loadable slot.
    load_save(dest)?;
    Ok(())
}

// ----------------------------------------------------------------
// GZip export / import. The archive is a single GZip stream whose
// payload is the estate bundle format: a sequence of
// (name, length, bytes) entries for every file in the slot,
// sorted by name for determinism.
// ----------------------------------------------------------------

fn bundle_bytes(slot: &Path) -> SaveResult<Vec<u8>> {
    let mut names: Vec<String> = Vec::new();
    let entries = fs::read_dir(slot).map_err(|e| io_err("read slot", &e))?;
    for entry in entries {
        let entry = entry.map_err(|e| io_err("read slot", &e))?;
        if entry.path().is_file() {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    names.sort();
    let mut out = Vec::new();
    for name in &names {
        let bytes = fs::read(slot.join(name)).map_err(|e| io_err("read slot file", &e))?;
        put_str(&mut out, name);
        put_u32(&mut out, u32::try_from(bytes.len()).unwrap_or(u32::MAX));
        out.extend_from_slice(&bytes);
    }
    Ok(out)
}

fn unbundle_bytes(bytes: &[u8], dest: &Path) -> SaveResult<()> {
    fs::create_dir_all(dest).map_err(|e| io_err("create dest", &e))?;
    let mut r = Reader { bytes, pos: 0 };
    while r.pos < bytes.len() {
        let name = r.string()?;
        if name.contains('/') || name.contains('\\') || name == ".." {
            return Err(SaveError::new(format!("unsafe entry name {name:?} in archive")));
        }
        let n = r.u32()? as usize;
        let data = r.take(n)?;
        fs::write(dest.join(&name), data).map_err(|e| io_err("write imported file", &e))?;
    }
    Ok(())
}

/// Export a slot folder as a single GZip archive file.
pub fn export_gzip(slot: &Path, out_path: &Path) -> SaveResult<()> {
    let bundle = bundle_bytes(slot)?;
    let gz = gzip_compress(&bundle);
    fs::write(out_path, gz).map_err(|e| io_err("write archive", &e))?;
    Ok(())
}

/// Import a GZip archive produced by `export_gzip` into a slot
/// folder; the restored folder must verify as a loadable slot.
pub fn import_gzip(archive: &Path, dest: &Path) -> SaveResult<()> {
    let gz = fs::read(archive).map_err(|e| io_err("read archive", &e))?;
    let bundle = gzip_decompress(&gz)?;
    unbundle_bytes(&bundle, dest)?;
    load_save(dest)?;
    Ok(())
}

// ----------------------------------------------------------------
// SHA-256 (FIPS 180-4), CRC-32 (IEEE), and GZip (RFC 1952) with
// DEFLATE (RFC 1951): stored-block compression on write, full
// inflate (stored / fixed-Huffman / dynamic-Huffman) on read, so
// archives produced by external GZip tools also import.
// ----------------------------------------------------------------

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// SHA-256 digest of `data`, lowercase hex.
#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = String::with_capacity(64);
    for word in h {
        out.push_str(&format!("{word:08x}"));
    }
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, slot) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        *slot = c;
    }
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc = table[((crc ^ u32::from(b)) & 0xff) as usize] ^ (crc >> 8);
    }
    crc ^ 0xffff_ffff
}

/// Wrap `data` in a GZip member using stored DEFLATE blocks.
#[must_use]
pub fn gzip_compress(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 64);
    // Header: magic, CM=8 (deflate), no flags, MTIME=0, XFL=0, OS=255.
    out.extend_from_slice(&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255]);
    // Stored blocks of at most 65535 bytes.
    let mut chunks: Vec<&[u8]> = data.chunks(65535).collect();
    if chunks.is_empty() {
        chunks.push(&[]);
    }
    let last = chunks.len() - 1;
    for (i, chunk) in chunks.iter().enumerate() {
        out.push(u8::from(i == last)); // BFINAL in bit 0, BTYPE=00
        let len = u16::try_from(chunk.len()).unwrap_or(u16::MAX);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    out.extend_from_slice(&crc32(data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

struct BitReader<'a> {
    bytes: &'a [u8],
    pos: usize,
    bit: u32,
}

impl<'a> BitReader<'a> {
    fn bits(&mut self, n: u32) -> SaveResult<u32> {
        let mut v = 0u32;
        for i in 0..n {
            let byte_idx = self.pos + ((self.bit / 8) as usize);
            let byte = self
                .bytes
                .get(byte_idx)
                .copied()
                .ok_or_else(|| SaveError::new("deflate stream overrun"))?;
            let bit = u32::from((byte >> (self.bit % 8)) & 1);
            v |= bit << i;
            self.bit += 1;
            if self.bit % 8 == 0 {
                self.pos += 1;
                self.bit = 0;
            }
        }
        Ok(v)
    }

    fn align_byte(&mut self) {
        if self.bit != 0 {
            self.pos += 1;
            self.bit = 0;
        }
    }
}

/// A canonical Huffman decoder built from code lengths.
struct Huffman {
    /// (code, length, symbol) sorted by (length, symbol).
    entries: Vec<(u32, u32, u16)>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Huffman {
        let max_len = lengths.iter().copied().max().unwrap_or(0);
        let mut bl_count = vec![0u32; (max_len + 1) as usize];
        for &l in lengths {
            if l > 0 {
                bl_count[l as usize] += 1;
            }
        }
        let mut code = 0u32;
        let mut next_code = vec![0u32; (max_len + 1) as usize];
        for bits in 1..=max_len as usize {
            code = (code + bl_count[bits - 1]) << 1;
            next_code[bits] = code;
        }
        let mut entries = Vec::new();
        for (sym, &l) in lengths.iter().enumerate() {
            if l > 0 {
                let c = next_code[l as usize];
                next_code[l as usize] += 1;
                entries.push((c, u32::from(l), u16::try_from(sym).unwrap_or(u16::MAX)));
            }
        }
        entries.sort_by_key(|&(c, l, s)| (l, c, s));
        Huffman { entries }
    }

    fn decode(&self, br: &mut BitReader<'_>) -> SaveResult<u16> {
        let mut code = 0u32;
        let mut len = 0u32;
        loop {
            code = (code << 1) | br.bits(1)?;
            len += 1;
            for &(c, l, s) in &self.entries {
                if l == len && c == code {
                    return Ok(s);
                }
            }
            if len > 15 {
                return Err(SaveError::new("invalid huffman code in deflate stream"));
            }
        }
    }
}

const LENGTH_BASE: [u32; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u32; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

fn inflate_block(
    br: &mut BitReader<'_>,
    lit: &Huffman,
    dist: &Huffman,
    out: &mut Vec<u8>,
) -> SaveResult<bool> {
    loop {
        let sym = lit.decode(br)?;
        match sym {
            0..=255 => out.push(u8::try_from(sym).unwrap_or(0)),
            256 => return Ok(true),
            257..=285 => {
                let idx = (sym - 257) as usize;
                if idx >= LENGTH_BASE.len() {
                    return Err(SaveError::new("invalid length symbol"));
                }
                let length = LENGTH_BASE[idx] + br.bits(LENGTH_EXTRA[idx])?;
                let dsym = dist.decode(br)? as usize;
                if dsym >= DIST_BASE.len() {
                    return Err(SaveError::new("invalid distance symbol"));
                }
                let distance = (DIST_BASE[dsym] + br.bits(DIST_EXTRA[dsym])?) as usize;
                if distance > out.len() {
                    return Err(SaveError::new("deflate distance too far back"));
                }
                for _ in 0..length {
                    let b = out[out.len() - distance];
                    out.push(b);
                }
            }
            _ => return Err(SaveError::new("invalid literal/length symbol")),
        }
    }
}

fn inflate(data: &[u8]) -> SaveResult<Vec<u8>> {
    let mut br = BitReader {
        bytes: data,
        pos: 0,
        bit: 0,
    };
    let mut out = Vec::new();
    loop {
        let bfinal = br.bits(1)?;
        let btype = br.bits(2)?;
        match btype {
            0 => {
                br.align_byte();
                let len_bytes = &br.bytes[br.pos..];
                if len_bytes.len() < 4 {
                    return Err(SaveError::new("truncated stored block"));
                }
                let len = u16::from_le_bytes([len_bytes[0], len_bytes[1]]) as usize;
                let nlen = u16::from_le_bytes([len_bytes[2], len_bytes[3]]) as usize;
                if len != (!nlen & 0xffff) {
                    return Err(SaveError::new("stored block length check failed"));
                }
                br.pos += 4;
                let chunk = br
                    .bytes
                    .get(br.pos..br.pos + len)
                    .ok_or_else(|| SaveError::new("truncated stored block"))?;
                out.extend_from_slice(chunk);
                br.pos += len;
            }
            1 => {
                let mut lit_lengths = [0u8; 288];
                for (i, l) in lit_lengths.iter_mut().enumerate() {
                    *l = if i < 144 {
                        8
                    } else if i < 256 {
                        9
                    } else if i < 280 {
                        7
                    } else {
                        8
                    };
                }
                let lit = Huffman::new(&lit_lengths);
                let dist = Huffman::new(&[5u8; 30]);
                inflate_block(&mut br, &lit, &dist, &mut out)?;
            }
            2 => {
                let hlit = br.bits(5)? as usize + 257;
                let hdist = br.bits(5)? as usize + 1;
                let hclen = br.bits(4)? as usize + 4;
                const ORDER: [usize; 19] = [
                    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                ];
                let mut code_lengths = [0u8; 19];
                for i in 0..hclen {
                    code_lengths[ORDER[i]] = u8::try_from(br.bits(3)?).unwrap_or(0);
                }
                let code_huff = Huffman::new(&code_lengths);
                let total = hlit + hdist;
                let mut lengths = vec![0u8; total];
                let mut i = 0;
                while i < total {
                    let sym = code_huff.decode(&mut br)?;
                    match sym {
                        0..=15 => {
                            lengths[i] = u8::try_from(sym).unwrap_or(0);
                            i += 1;
                        }
                        16 => {
                            if i == 0 {
                                return Err(SaveError::new("repeat with no previous length"));
                            }
                            let prev = lengths[i - 1];
                            let repeat = 3 + br.bits(2)? as usize;
                            for _ in 0..repeat {
                                if i >= total {
                                    return Err(SaveError::new("code length overrun"));
                                }
                                lengths[i] = prev;
                                i += 1;
                            }
                        }
                        17 => {
                            let repeat = 3 + br.bits(3)? as usize;
                            i += repeat;
                            if i > total {
                                return Err(SaveError::new("code length overrun"));
                            }
                        }
                        18 => {
                            let repeat = 11 + br.bits(7)? as usize;
                            i += repeat;
                            if i > total {
                                return Err(SaveError::new("code length overrun"));
                            }
                        }
                        _ => return Err(SaveError::new("invalid code-length symbol")),
                    }
                }
                let lit = Huffman::new(&lengths[..hlit]);
                let dist = Huffman::new(&lengths[hlit..]);
                inflate_block(&mut br, &lit, &dist, &mut out)?;
            }
            _ => return Err(SaveError::new("reserved deflate block type")),
        }
        if bfinal == 1 {
            return Ok(out);
        }
    }
}

/// Decompress a single-member GZip stream, verifying CRC-32 and
/// the uncompressed length against the trailer.
pub fn gzip_decompress(gz: &[u8]) -> SaveResult<Vec<u8>> {
    if gz.len() < 18 || gz[0] != 0x1f || gz[1] != 0x8b || gz[2] != 8 {
        return Err(SaveError::new("not a gzip stream"));
    }
    let flg = gz[3];
    let mut pos = 10;
    if flg & 0x04 != 0 {
        // FEXTRA
        if pos + 2 > gz.len() {
            return Err(SaveError::new("truncated gzip header"));
        }
        let xlen = u16::from_le_bytes([gz[pos], gz[pos + 1]]) as usize;
        pos += 2 + xlen;
    }
    if flg & 0x08 != 0 {
        // FNAME
        while pos < gz.len() && gz[pos] != 0 {
            pos += 1;
        }
        pos += 1;
    }
    if flg & 0x10 != 0 {
        // FCOMMENT
        while pos < gz.len() && gz[pos] != 0 {
            pos += 1;
        }
        pos += 1;
    }
    if flg & 0x02 != 0 {
        // FHCRC
        pos += 2;
    }
    if pos + 8 > gz.len() {
        return Err(SaveError::new("truncated gzip stream"));
    }
    let trailer = &gz[gz.len() - 8..];
    let expect_crc = u32::from_le_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
    let expect_len = u32::from_le_bytes([trailer[4], trailer[5], trailer[6], trailer[7]]);
    let out = inflate(&gz[pos..gz.len() - 8])?;
    if crc32(&out) != expect_crc {
        return Err(SaveError::new("gzip CRC-32 mismatch"));
    }
    if out.len() as u32 != expect_len {
        return Err(SaveError::new("gzip length mismatch"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn crc32_known_vector() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn gzip_round_trip_stored() {
        let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let gz = gzip_compress(&data);
        assert_eq!(&gz[0..3], &[0x1f, 0x8b, 8]);
        assert_eq!(gzip_decompress(&gz).unwrap(), data);
        assert_eq!(gzip_decompress(&gzip_compress(&[])).unwrap(), Vec::<u8>::new());
    }

    #[test]
    fn gzip_decodes_external_deflate_stream() {
        // Produced by zlib (deflate, level 9) over the payload
        // "maji-iki s3 gzip inflate vector 0123456789" and wrapped
        // in a gzip member; exercises fixed/dynamic Huffman paths.
        let hex = "1f8b0800000000000003cb4dcccad4cdccce5428365648afca2c50c8cc4bcb492c4955284b4d2ec92f523030343236313533b7b004002acac82f2a000000";
        let mut gz = Vec::new();
        for i in (0..hex.len()).step_by(2) {
            gz.push(u8::from_str_radix(&hex[i..i + 2], 16).unwrap());
        }
        let out = gzip_decompress(&gz).unwrap();
        assert_eq!(out, b"maji-iki s3 gzip inflate vector 0123456789");
    }

    #[test]
    fn encode_decode_round_trip() {
        let mut rec = Record::new();
        rec.insert("loop_counter".into(), Value::Int(3));
        rec.insert("name".into(), Value::Text("テスト".into()));
        rec.insert("flag".into(), Value::Flag(true));
        rec.insert(
            "list".into(),
            Value::List(vec![Value::Int(1), Value::Text("x".into())]),
        );
        let data = CategoryData::Record(rec);
        let bytes = encode_file("Pla", SAVE_DATA_VER, 1, &data);
        let (ver, back) = decode_file(&bytes, "Pla").unwrap();
        assert_eq!(ver, 1);
        assert_eq!(back, data);
        // Tamper: any single-byte change breaks the tag.
        let mut bad = bytes.clone();
        bad[20] ^= 0xff;
        assert!(decode_file(&bad, "Pla").is_err());
    }

    fn sample_state(marker: i64) -> GameState {
        let mut state = GameState::new();
        if let Some(CategoryData::Record(pla)) = state.categories.get_mut(&Category::Pla) {
            pla.insert("loop_counter".into(), Value::Int(marker));
            pla.insert("loop_day".into(), Value::Int(2));
            pla.insert("Lv".into(), Value::Int(12));
            pla.insert("Inmon_Lv".into(), Value::Int(4));
            pla.insert("coin".into(), Value::Int(1000 + marker));
        }
        if let Some(CategoryData::Table(skill)) = state.categories.get_mut(&Category::Skill) {
            skill.push(vec![Value::Int(marker), Value::Text("skill".into())]);
        }
        let mut run = Record::new();
        run.insert("floor".into(), Value::Int(3));
        run.insert("loop_day".into(), Value::Int(6));
        state.run = Some(run);
        state
    }

    fn temp_slot(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "maji-iki-s3-{}-{}",
            std::process::id(),
            tag
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn save_round_trip_identity() {
        let dir = temp_slot("roundtrip");
        let state = sample_state(7);
        write_save(&dir, &state).unwrap();
        let outcome = load_save(&dir).unwrap();
        assert_eq!(outcome.state, state);
        assert_eq!(outcome.recovered_from, Generation::Primary);
        // 12 category files + Run.dat on disk.
        let files = fs::read_dir(&dir).unwrap().count();
        assert_eq!(files, 13);
        let info = slot_info(&dir).unwrap();
        assert_eq!(info.loop_count, 7);
        assert_eq!(info.loop_day, 2);
        assert_eq!(info.pla_lv, 12);
        assert_eq!(info.inmon_lv, 4);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn backup_generations_recover_corrupted_primary() {
        let dir = temp_slot("backup");
        let v1 = sample_state(1);
        let v2 = sample_state(2);
        let v3 = sample_state(3);
        write_save(&dir, &v1).unwrap();
        write_save(&dir, &v2).unwrap();
        write_save(&dir, &v3).unwrap();
        // Corrupt every primary: load must recover v2 from .bak.
        corrupt_primaries(&dir);
        let outcome = load_save(&dir).unwrap();
        assert_eq!(outcome.state, v2);
        assert_eq!(outcome.recovered_from, Generation::Backup(0));
        // Corrupt the .bak generation too: recover v1 from .bak1.
        corrupt_backups(&dir, 0);
        let outcome = load_save(&dir).unwrap();
        assert_eq!(outcome.state, v1);
        assert_eq!(outcome.recovered_from, Generation::Backup(1));
        let _ = fs::remove_dir_all(&dir);
    }

    fn corrupt(path: &Path) {
        let mut bytes = fs::read(path).unwrap();
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0xff;
        fs::write(path, bytes).unwrap();
    }

    fn corrupt_primaries(dir: &Path) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if name.ends_with(".dat") {
                corrupt(&path);
            }
        }
    }

    fn corrupt_backups(dir: &Path, generation: u32) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let suffix = if generation == 0 {
                ".dat.bak".to_string()
            } else {
                format!(".dat.bak{generation}")
            };
            if name.ends_with(&suffix) {
                corrupt(&path);
            }
        }
    }

    #[test]
    fn all_generations_corrupt_is_an_error() {
        let dir = temp_slot("allbad");
        write_save(&dir, &sample_state(1)).unwrap();
        write_save(&dir, &sample_state(2)).unwrap();
        for entry in fs::read_dir(&dir).unwrap() {
            corrupt(&entry.unwrap().path());
        }
        assert!(load_save(&dir).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn slot_archive_swap_import_and_gzip_identity() {
        let root = temp_slot("slots");
        let a = root.join("SlotA");
        let b = root.join("SlotB");
        let sa = sample_state(11);
        let sb = sample_state(22);
        write_save(&a, &sa).unwrap();
        write_save(&b, &sb).unwrap();

        // Archive: _Archive copy loads identically.
        let archived = archive_slot(&a).unwrap();
        assert!(archived.file_name().unwrap().to_string_lossy().ends_with("_Archive"));
        assert_eq!(load_save(&archived).unwrap().state, sa);
        // Second archive takes the _Archive2 name.
        let archived2 = archive_slot(&a).unwrap();
        assert!(archived2
            .file_name()
            .unwrap()
            .to_string_lossy()
            .ends_with("_Archive2"));

        // Swap: contents exchange exactly.
        swap_slots(&a, &b).unwrap();
        assert_eq!(load_save(&a).unwrap().state, sb);
        assert_eq!(load_save(&b).unwrap().state, sa);
        assert!(!root.join("_Swap").exists());

        // Import from an external folder.
        let external = root.join("External");
        write_save(&external, &sample_state(33)).unwrap();
        let dest = root.join("Imported");
        import_slot(&external, &dest).unwrap();
        assert_eq!(load_save(&dest).unwrap().state, sample_state(33));

        // GZip export / import identity.
        let archive_path = root.join("slot-a.gz");
        export_gzip(&a, &archive_path).unwrap();
        let restored = root.join("Restored");
        import_gzip(&archive_path, &restored).unwrap();
        assert_eq!(load_save(&restored).unwrap().state, sb);

        // Slot listing sees the save-bearing folders.
        let infos = list_slots(&root).unwrap();
        assert!(infos.iter().any(|i| i.name == "SlotA" && i.loop_count == 22));
        let _ = fs::remove_dir_all(&root);
    }
}
