//! The 0.551 save-format delta (closure §1.12), implemented as
//! the successor layer over the 0.470 estate format in
//! [`crate::save`].
//!
//! Enumeration of record: DISPO-20261220-written.md §2, from the
//! recovered 0.551 code. The core does not change shape — the
//! same 12 categories + Run, `Run` data_version still 10 — the
//! delta is:
//!
//! * `SaveDataVer` **24 → 42**: LoadData forces 42 when the
//!   loaded Sys value differs, retains the pre-version as
//!   `SaveDataPreVer`, and the legacy migrations key off it.
//!   This module implements read/write across the whole span:
//!   a state whose Sys carries any version in 24..=42 loads,
//!   migrates to 42 semantics, and writes back as 42; versions
//!   outside the span are refused by name.
//! * `Pla.Upgrade()` floors `Pla.DataVersion` at **18**; the
//!   replay-share upload feature is gated at `DataVersion >= 22`.
//! * **11 new persisted fields** in the Pla record (see
//!   [`NEW_FIELDS_0551`]), inserted with defaults by migration.
//! * **Five new persistence surfaces**: replay files
//!   (`.detreplay.gz`, [`REPLAY_VERSION`] 34, rotation/best/
//!   shared retention, a 19-key inherit set), the replay
//!   start-state blob riding inside every replay, the
//!   `.autoplay/` directory (10 named files) with the
//!   DetChecksum event lines, the PlayLog rows inside
//!   `Pla.play_log_csv`, and the replay-share index/markers —
//!   plus the external `SaveBackup/` whole-slot rotation.
//!
//! Start-state blob encoding: the original serialises the blob
//! with BinaryFormatter (NRBF). Whether the original's Pla
//! graph emits NRBF bytes is **undetermined and excluded by
//! Owner ruling** (closure Addendum H) — so the estate blob is
//! encoded with the MJSAVE1 category-payload encoding instead,
//! and no NRBF byte form is produced or claimed.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::save::{
    Category, CategoryData, GameState, LoadOutcome, Record, SaveError, Value, decode_category_data,
    encode_category_data, gzip_compress, gzip_decompress, load_save, sha256_hex, write_save,
};

fn err(message: impl Into<String>) -> SaveError {
    SaveError {
        message: message.into(),
    }
}

type DeltaResult<T> = Result<T, SaveError>;

/// The 0.551 save-data version (census: `SaveDataVer` 42).
pub const SAVE_DATA_VER_0551: u32 = 42;
/// The lowest readable save-data version: the 0.470 baseline.
pub const SAVE_DATA_VER_MIN: u32 = 24;
/// `Pla.Upgrade()` floors `Pla.DataVersion` here (census: 18).
pub const PLA_DATA_VERSION_FLOOR: i64 = 18;
/// Replay-share upload requires `Pla.DataVersion >= 22`.
pub const REPLAY_SHARE_MIN_PLA_DATA_VERSION: i64 = 22;

/// The kind of a new 0.551 Pla field, which fixes its default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewFieldKind {
    /// A string field; default is the empty string.
    Text,
    /// An integer field; default is 0.
    Int,
}

/// The 11 new persisted Pla/Save fields of the 0.551 delta, in
/// the enumeration's order, each with the kind that fixes the
/// default migration inserts when the field is absent.
pub const NEW_FIELDS_0551: [(&str, NewFieldKind); 11] = [
    ("play_log_csv", NewFieldKind::Text),
    ("replay_mode", NewFieldKind::Text),
    ("replay_share_list_mode", NewFieldKind::Text),
    ("replay_record_off", NewFieldKind::Int),
    ("autoplay_seg_menu", NewFieldKind::Int),
    ("autoplay_seg_zako", NewFieldKind::Int),
    ("autoplay_seg_boss", NewFieldKind::Int),
    ("replay_share_notified_bits", NewFieldKind::Int),
    ("replay_share_upload", NewFieldKind::Int),
    ("replay_rank_upload", NewFieldKind::Int),
    ("_autoplay_drive", NewFieldKind::Text),
];

fn new_field_default(kind: NewFieldKind) -> Value {
    match kind {
        NewFieldKind::Text => Value::Text(String::new()),
        NewFieldKind::Int => Value::Int(0),
    }
}

/// Refuse a save-data version outside the supported span,
/// naming the version and the bound it crosses.
pub fn check_version_span(version: u32) -> DeltaResult<()> {
    if version < SAVE_DATA_VER_MIN {
        return Err(err(format!(
            "save data version {version} is below the supported span \
             (minimum {SAVE_DATA_VER_MIN}, the 0.470 baseline); refusing to load"
        )));
    }
    if version > SAVE_DATA_VER_0551 {
        return Err(err(format!(
            "save data version {version} is above the supported span \
             (maximum {SAVE_DATA_VER_0551}, the 0.551 delta); refusing to load"
        )));
    }
    Ok(())
}

/// The `SaveDataVer` a state carries in its Sys record.
pub fn save_data_ver_of(state: &GameState) -> DeltaResult<u32> {
    let sys = match state.categories.get(&Category::Sys) {
        Some(CategoryData::Record(rec)) => rec,
        _ => return Err(err("Sys category is missing or not a record")),
    };
    match sys.get("SaveDataVer") {
        Some(Value::Int(v)) => {
            u32::try_from(*v).map_err(|_| err(format!("SaveDataVer {v} is not a valid version")))
        }
        _ => Err(err("Sys record carries no integer SaveDataVer")),
    }
}

fn pla_record_mut(state: &mut GameState) -> DeltaResult<&mut Record> {
    match state.categories.get_mut(&Category::Pla) {
        Some(CategoryData::Record(rec)) => Ok(rec),
        _ => Err(err("Pla category is missing or not a record")),
    }
}

fn pla_int(state: &GameState, key: &str) -> i64 {
    match state.pla().and_then(|r| r.get(key)) {
        Some(Value::Int(v)) => *v,
        _ => 0,
    }
}

/// `Pla.DataVersion` (0 when absent or malformed).
#[must_use]
pub fn pla_data_version(state: &GameState) -> i64 {
    pla_int(state, "DataVersion")
}

/// The replay-share gate of record: upload is available only
/// at `Pla.DataVersion >= 22`.
#[must_use]
pub fn replay_share_upload_allowed(state: &GameState) -> bool {
    pla_data_version(state) >= REPLAY_SHARE_MIN_PLA_DATA_VERSION
}

/// What a migration to 0.551 semantics did to a state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationReport {
    /// The `SaveDataVer` the state carried before migration.
    pub from_version: u32,
    /// Always [`SAVE_DATA_VER_0551`] after a successful migration.
    pub to_version: u32,
    /// New 0.551 fields that were absent and got their default,
    /// in [`NEW_FIELDS_0551`] order.
    pub fields_added: Vec<&'static str>,
    /// `Pla.DataVersion` before the floor was applied.
    pub pla_data_version_before: i64,
    /// `Pla.DataVersion` after the floor (at least 18).
    pub pla_data_version_after: i64,
    /// True when the state already carried full 0.551 semantics
    /// and migration changed nothing.
    pub already_current: bool,
}

/// Migrate a state to 0.551 save semantics, in place:
///
/// * the version span is checked (refusal by name outside it);
/// * `SaveDataPreVer` retains the pre-migration version when it
///   differs from 42, and `SaveDataVer` becomes 42;
/// * `Pla.DataVersion` is floored at 18;
/// * each of the 11 new fields that is absent is inserted with
///   its default; present fields are never overwritten.
///
/// Idempotent: migrating a migrated (or native 42) state
/// changes nothing and reports `already_current`.
pub fn migrate_to_0551(state: &mut GameState) -> DeltaResult<MigrationReport> {
    let from = save_data_ver_of(state)?;
    check_version_span(from)?;

    let dv_before = pla_data_version(state);
    let mut fields_added: Vec<&'static str> = Vec::new();
    {
        let pla = pla_record_mut(state)?;
        for (name, kind) in NEW_FIELDS_0551 {
            if !pla.contains_key(name) {
                pla.insert(name.to_string(), new_field_default(kind));
                fields_added.push(name);
            }
        }
        if dv_before < PLA_DATA_VERSION_FLOOR {
            pla.insert(
                "DataVersion".to_string(),
                Value::Int(PLA_DATA_VERSION_FLOOR),
            );
        }
    }
    let dv_after = pla_data_version(state);

    {
        let sys = match state.categories.get_mut(&Category::Sys) {
            Some(CategoryData::Record(rec)) => rec,
            _ => return Err(err("Sys category is missing or not a record")),
        };
        if from != SAVE_DATA_VER_0551 {
            sys.insert("SaveDataPreVer".to_string(), Value::Int(i64::from(from)));
        }
        sys.insert(
            "SaveDataVer".to_string(),
            Value::Int(i64::from(SAVE_DATA_VER_0551)),
        );
    }

    let already_current = from == SAVE_DATA_VER_0551
        && fields_added.is_empty()
        && dv_before >= PLA_DATA_VERSION_FLOOR;
    Ok(MigrationReport {
        from_version: from,
        to_version: SAVE_DATA_VER_0551,
        fields_added,
        pla_data_version_before: dv_before,
        pla_data_version_after: dv_after,
        already_current,
    })
}

/// Load a slot and migrate it to 0.551 semantics. The loaded
/// version is span-checked before migration, so an out-of-span
/// slot is refused by name here even though the baseline
/// loader reads it.
pub fn load_and_migrate(dir: &Path) -> DeltaResult<(LoadOutcome, MigrationReport)> {
    let mut outcome = load_save(dir)?;
    let report = migrate_to_0551(&mut outcome.state)?;
    Ok((outcome, report))
}

/// Migrate a copy of `state` to 0.551 semantics and write it;
/// the files land under the 42 version (names and stamps
/// follow the state's Sys `SaveDataVer`).
pub fn write_save_migrated(dir: &Path, state: &GameState) -> DeltaResult<MigrationReport> {
    let mut migrated = state.clone();
    let report = migrate_to_0551(&mut migrated)?;
    write_save(dir, &migrated)?;
    Ok(report)
}

// ----------------------------------------------------------------
// PlayLog: per-game-version statistics rows serialised as
// semicolon text inside the Pla record's `play_log_csv` field.
// Row format (enumeration §2e):
//   v=<ver>;t=<play-seconds>;boot=<n>;
//   k<lib>=<enter>/<clear>/<death>/<maxFloor>   (per library)
//   in=<key>/<mouse>/<pad>/<touch>;last=<yyyyMMdd>
// Rows are newline-joined inside the field; KEEP_VERSIONS rows
// are retained.
// ----------------------------------------------------------------

/// PlayLog rows retained in `play_log_csv` (census: 4).
pub const PLAYLOG_KEEP_VERSIONS: usize = 4;

/// One library's PlayLog counters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayLogLib {
    /// The library key (the `<lib>` in `k<lib>=...`).
    pub key: String,
    /// Times entered.
    pub enter: i64,
    /// Times cleared.
    pub clear: i64,
    /// Deaths.
    pub death: i64,
    /// Deepest floor reached.
    pub max_floor: i64,
}

/// One PlayLog row (one game version's statistics).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayLogRow {
    /// Game version string (`v=`).
    pub version: String,
    /// Play seconds (`t=`).
    pub play_seconds: i64,
    /// Boot count (`boot=`).
    pub boot: i64,
    /// Per-library counters, in row order.
    pub libs: Vec<PlayLogLib>,
    /// Keyboard input count (`in=` first component).
    pub input_key: i64,
    /// Mouse input count.
    pub input_mouse: i64,
    /// Gamepad input count.
    pub input_pad: i64,
    /// Touch input count.
    pub input_touch: i64,
    /// Last played date, `yyyyMMdd` (`last=`).
    pub last: String,
}

fn parse_i64(field: &str, text: &str) -> DeltaResult<i64> {
    text.parse::<i64>().map_err(|_| {
        err(format!(
            "PlayLog field {field} has non-integer value {text:?}"
        ))
    })
}

fn parse_quad(field: &str, text: &str) -> DeltaResult<[i64; 4]> {
    let parts: Vec<&str> = text.split('/').collect();
    if parts.len() != 4 {
        return Err(err(format!(
            "PlayLog field {field} expects 4 slash-separated counts, got {text:?}"
        )));
    }
    Ok([
        parse_i64(field, parts[0])?,
        parse_i64(field, parts[1])?,
        parse_i64(field, parts[2])?,
        parse_i64(field, parts[3])?,
    ])
}

impl PlayLogRow {
    /// Serialise to the semicolon row format.
    #[must_use]
    pub fn to_line(&self) -> String {
        let mut out = format!(
            "v={};t={};boot={}",
            self.version, self.play_seconds, self.boot
        );
        for lib in &self.libs {
            out.push_str(&format!(
                ";k{}={}/{}/{}/{}",
                lib.key, lib.enter, lib.clear, lib.death, lib.max_floor
            ));
        }
        out.push_str(&format!(
            ";in={}/{}/{}/{};last={}",
            self.input_key, self.input_mouse, self.input_pad, self.input_touch, self.last
        ));
        out
    }

    /// Parse one row; unknown or malformed fields are refused
    /// by name.
    pub fn parse(line: &str) -> DeltaResult<PlayLogRow> {
        let mut version: Option<String> = None;
        let mut play_seconds: Option<i64> = None;
        let mut boot: Option<i64> = None;
        let mut libs: Vec<PlayLogLib> = Vec::new();
        let mut input: Option<[i64; 4]> = None;
        let mut last: Option<String> = None;
        for token in line.split(';') {
            let (key, value) = token
                .split_once('=')
                .ok_or_else(|| err(format!("PlayLog token {token:?} has no '='")))?;
            match key {
                "v" => version = Some(value.to_string()),
                "t" => play_seconds = Some(parse_i64("t", value)?),
                "boot" => boot = Some(parse_i64("boot", value)?),
                "in" => input = Some(parse_quad("in", value)?),
                "last" => last = Some(value.to_string()),
                _ => {
                    if let Some(lib_key) = key.strip_prefix('k') {
                        if lib_key.is_empty() {
                            return Err(err("PlayLog library token has an empty key"));
                        }
                        let q = parse_quad(key, value)?;
                        libs.push(PlayLogLib {
                            key: lib_key.to_string(),
                            enter: q[0],
                            clear: q[1],
                            death: q[2],
                            max_floor: q[3],
                        });
                    } else {
                        return Err(err(format!("unknown PlayLog field {key:?}")));
                    }
                }
            }
        }
        let input = input.ok_or_else(|| err("PlayLog row is missing the in= field"))?;
        Ok(PlayLogRow {
            version: version.ok_or_else(|| err("PlayLog row is missing the v= field"))?,
            play_seconds: play_seconds.ok_or_else(|| err("PlayLog row is missing the t= field"))?,
            boot: boot.ok_or_else(|| err("PlayLog row is missing the boot= field"))?,
            libs,
            input_key: input[0],
            input_mouse: input[1],
            input_pad: input[2],
            input_touch: input[3],
            last: last.ok_or_else(|| err("PlayLog row is missing the last= field"))?,
        })
    }
}

/// Parse the whole `play_log_csv` field into rows (empty field
/// = no rows).
pub fn playlog_rows(csv: &str) -> DeltaResult<Vec<PlayLogRow>> {
    if csv.is_empty() {
        return Ok(Vec::new());
    }
    csv.lines().map(PlayLogRow::parse).collect()
}

/// Append a row to a Pla record's `play_log_csv`, retaining
/// only the newest [`PLAYLOG_KEEP_VERSIONS`] rows.
pub fn append_playlog(pla: &mut Record, row: &PlayLogRow) -> DeltaResult<()> {
    let existing = match pla.get("play_log_csv") {
        Some(Value::Text(s)) => s.clone(),
        _ => String::new(),
    };
    let mut rows = playlog_rows(&existing)?;
    rows.push(row.clone());
    if rows.len() > PLAYLOG_KEEP_VERSIONS {
        rows.drain(..rows.len() - PLAYLOG_KEEP_VERSIONS);
    }
    let joined = rows
        .iter()
        .map(PlayLogRow::to_line)
        .collect::<Vec<_>>()
        .join("\n");
    pla.insert("play_log_csv".to_string(), Value::Text(joined));
    Ok(())
}

// ----------------------------------------------------------------
// Replay files (enumeration §2b/§2c/§2g): gzip'd text,
// extension `.detreplay.gz`, in `<SavePath>/replays/` plus a
// `shared/` subdirectory. The estate text format is:
//
//   MJREPLAY1
//   replay_version=34
//   body_id=<SHA-256 hex of the body bytes>
//   inherit.<key>=<scalar>          (inherit set, see below)
//   start_state=<base64 of the estate-encoded blob>
//   body=<base64 of the recorded body bytes>
//
// Only replay version 34 is playable (MIN = MAX = 34), so any
// other version is refused by name on decode.
// ----------------------------------------------------------------

/// The only playable replay format version (census: 34).
pub const REPLAY_VERSION: u32 = 34;
/// Rotation files kept per stage (census: `KEEP = 5`).
pub const REPLAY_KEEP: usize = 5;
/// Shared replays kept (census: `KEEP_SHARED = 10`).
pub const REPLAY_KEEP_SHARED: usize = 10;
/// The replay file extension (the content is gzip'd text).
pub const REPLAY_EXT: &str = ".detreplay.gz";

/// The 19-key migration/inherit set (`MIGRATE_INHERIT`): the
/// identity keys a replay carries and a migration inherits.
pub const MIGRATE_INHERIT_KEYS: [&str; 19] = [
    "recorded_at",
    "stage",
    "seed",
    "reset_seed",
    "clear_rank",
    "inmon_lv",
    "hands",
    "zetcho",
    "zetcho_owned",
    "premium",
    "loop",
    "tier",
    "start_state",
    "jailbreak",
    "jailbreak_ok",
    "autoplay",
    "nick",
    "rank",
    "rank_caps",
];

/// The 10 table categories a start-state blob carries, in
/// census order (all categories except Sys and Pla).
pub const START_STATE_TABLES: [Category; 10] = [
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

/// Settings keys the blob's `ViewerEnv` reads from / writes to
/// the save (the census names these among its 24 fields; the
/// env is carried as an opaque record, so unnamed fields
/// round-trip untouched).
pub const VIEWER_ENV_KEYS: [&str; 8] = [
    "sound",
    "full_screen",
    "volumes",
    "language",
    "nsfw_frag",
    "replay_share_upload",
    "replay_rank_upload",
    "nickname",
];

/// Collect the ViewerEnv record from a Pla record: the known
/// settings keys that are present.
#[must_use]
pub fn viewer_env_from_pla(pla: &Record) -> Record {
    let mut env = Record::new();
    for key in VIEWER_ENV_KEYS {
        if let Some(v) = pla.get(key) {
            env.insert(key.to_string(), v.clone());
        }
    }
    env
}

/// The replay start-state blob: a full save-state snapshot
/// (Pla + the 10 tables) plus the viewer environment and the
/// run accumulator. Estate-encoded (see the module header on
/// the NRBF exclusion).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayStartState {
    /// The blob's own data version.
    pub data_version: u32,
    /// The Pla master record snapshot.
    pub pla: Record,
    /// The 10 ArrayList tables, by category.
    pub tables: BTreeMap<Category, Vec<Vec<Value>>>,
    /// Viewer environment settings.
    pub viewer_env: Record,
    /// Run accumulator record.
    pub run_accum: Record,
}

/// One replay: its inherit identity, its start-state blob,
/// and the recorded body bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replay {
    /// Inherit/identity values (scalar values only; keyed by
    /// the [`MIGRATE_INHERIT_KEYS`] names and any extras).
    pub inherit: Record,
    /// The start-state snapshot riding inside the replay.
    pub start_state: ReplayStartState,
    /// The recorded body bytes; the file identity is the
    /// SHA-256 of these bytes.
    pub body: Vec<u8>,
}

impl Replay {
    /// The replay's body id: SHA-256 hex of the body bytes.
    #[must_use]
    pub fn body_id(&self) -> String {
        sha256_hex(&self.body)
    }
}

fn put_u32le(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn encode_blob(state: &ReplayStartState) -> DeltaResult<Vec<u8>> {
    fn section(out: &mut Vec<u8>, data: &CategoryData) {
        let bytes = encode_category_data(data);
        put_u32le(out, u32::try_from(bytes.len()).unwrap_or(u32::MAX));
        out.extend_from_slice(&bytes);
    }
    let mut out = Vec::new();
    put_u32le(&mut out, state.data_version);
    section(&mut out, &CategoryData::Record(state.pla.clone()));
    for cat in START_STATE_TABLES {
        let rows = state.tables.get(&cat).ok_or_else(|| {
            err(format!(
                "replay start state is missing table {}",
                cat.name()
            ))
        })?;
        section(&mut out, &CategoryData::Table(rows.clone()));
    }
    section(&mut out, &CategoryData::Record(state.viewer_env.clone()));
    section(&mut out, &CategoryData::Record(state.run_accum.clone()));
    Ok(out)
}

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Cursor<'_> {
    fn take(&mut self, n: usize) -> DeltaResult<&[u8]> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| err("length overflow in replay start state"))?;
        let slice = self
            .bytes
            .get(self.pos..end)
            .ok_or_else(|| err("unexpected end of replay start state"))?;
        self.pos = end;
        Ok(slice)
    }

    fn u32(&mut self) -> DeltaResult<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn section(&mut self) -> DeltaResult<CategoryData> {
        let n = self.u32()? as usize;
        decode_category_data(self.take(n)?)
    }
}

fn decode_blob(bytes: &[u8]) -> DeltaResult<ReplayStartState> {
    fn as_record(data: CategoryData, what: &str) -> DeltaResult<Record> {
        match data {
            CategoryData::Record(rec) => Ok(rec),
            CategoryData::Table(_) => {
                Err(err(format!("replay start state {what} is not a record")))
            }
        }
    }
    let mut cur = Cursor { bytes, pos: 0 };
    let data_version = cur.u32()?;
    let pla = as_record(cur.section()?, "Pla")?;
    let mut tables = BTreeMap::new();
    for cat in START_STATE_TABLES {
        match cur.section()? {
            CategoryData::Table(rows) => {
                tables.insert(cat, rows);
            }
            CategoryData::Record(_) => {
                return Err(err(format!(
                    "replay start state table {} is not a table",
                    cat.name()
                )));
            }
        }
    }
    let viewer_env = as_record(cur.section()?, "ViewerEnv")?;
    let run_accum = as_record(cur.section()?, "RunAccum")?;
    if cur.pos != bytes.len() {
        return Err(err("trailing bytes in replay start state"));
    }
    Ok(ReplayStartState {
        data_version,
        pla,
        tables,
        viewer_env,
        run_accum,
    })
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = u32::from_be_bytes([0, b[0], b[1], b[2]]);
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            B64[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

fn b64_decode(text: &str) -> DeltaResult<Vec<u8>> {
    fn val(c: u8) -> DeltaResult<u32> {
        match c {
            b'A'..=b'Z' => Ok(u32::from(c - b'A')),
            b'a'..=b'z' => Ok(u32::from(c - b'a') + 26),
            b'0'..=b'9' => Ok(u32::from(c - b'0') + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(err(format!("invalid base64 character {:?}", char::from(c)))),
        }
    }
    let bytes = text.as_bytes();
    if bytes.len() % 4 != 0 {
        return Err(err("base64 text length is not a multiple of 4"));
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks_exact(4) {
        let pad = usize::from(chunk[3] == b'=') + usize::from(chunk[2] == b'=');
        let mut n: u32 = 0;
        for (i, c) in chunk.iter().enumerate() {
            let v = if *c == b'=' {
                if i < 2 {
                    return Err(err("base64 padding in a non-final position"));
                }
                0
            } else {
                val(*c)?
            };
            n = (n << 6) | v;
        }
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Ok(out)
}

fn escape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '%' => out.push_str("%25"),
            '=' => out.push_str("%3D"),
            '\n' => out.push_str("%0A"),
            '\r' => out.push_str("%0D"),
            _ => out.push(c),
        }
    }
    out
}

fn unescape_text(s: &str) -> DeltaResult<String> {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let h1 = chars
            .next()
            .ok_or_else(|| err("truncated % escape in replay header"))?;
        let h2 = chars
            .next()
            .ok_or_else(|| err("truncated % escape in replay header"))?;
        let code = format!("{h1}{h2}");
        match code.as_str() {
            "25" => out.push('%'),
            "3D" => out.push('='),
            "0A" => out.push('\n'),
            "0D" => out.push('\r'),
            _ => return Err(err(format!("unknown % escape %{code} in replay header"))),
        }
    }
    Ok(out)
}

fn encode_inherit_value(key: &str, value: &Value) -> DeltaResult<String> {
    match value {
        Value::Int(i) => Ok(format!("i:{i}")),
        Value::Flag(b) => Ok(format!("f:{}", u8::from(*b))),
        Value::Text(s) => Ok(format!("s:{}", escape_text(s))),
        Value::List(_) => Err(err(format!(
            "replay inherit key {key} holds a list; header values must be scalar"
        ))),
    }
}

fn decode_inherit_value(text: &str) -> DeltaResult<Value> {
    if let Some(rest) = text.strip_prefix("i:") {
        rest.parse::<i64>()
            .map(Value::Int)
            .map_err(|_| err(format!("replay inherit integer {rest:?} does not parse")))
    } else if let Some(rest) = text.strip_prefix("f:") {
        match rest {
            "0" => Ok(Value::Flag(false)),
            "1" => Ok(Value::Flag(true)),
            _ => Err(err(format!("replay inherit flag {rest:?} is not 0 or 1"))),
        }
    } else if let Some(rest) = text.strip_prefix("s:") {
        Ok(Value::Text(unescape_text(rest)?))
    } else {
        Err(err(format!(
            "replay inherit value {text:?} has no type prefix"
        )))
    }
}

/// Encode a replay to its `.detreplay.gz` byte form.
pub fn encode_replay(replay: &Replay) -> DeltaResult<Vec<u8>> {
    let mut text = String::new();
    text.push_str("MJREPLAY1\n");
    text.push_str(&format!("replay_version={REPLAY_VERSION}\n"));
    text.push_str(&format!("body_id={}\n", replay.body_id()));
    // Inherit keys first in census order, then any extras in
    // sorted (BTreeMap) order: deterministic encoding.
    let mut written: Vec<&str> = Vec::new();
    for key in MIGRATE_INHERIT_KEYS {
        if let Some(v) = replay.inherit.get(key) {
            text.push_str(&format!(
                "inherit.{key}={}\n",
                encode_inherit_value(key, v)?
            ));
            written.push(key);
        }
    }
    for (key, v) in &replay.inherit {
        if !written.contains(&key.as_str()) {
            text.push_str(&format!(
                "inherit.{key}={}\n",
                encode_inherit_value(key, v)?
            ));
        }
    }
    text.push_str(&format!(
        "start_state={}\n",
        b64_encode(&encode_blob(&replay.start_state)?)
    ));
    text.push_str(&format!("body={}\n", b64_encode(&replay.body)));
    Ok(gzip_compress(text.as_bytes()))
}

/// Decode a `.detreplay.gz` byte form. Version, body id, and
/// structure are all verified; failures are named.
pub fn decode_replay(gz: &[u8]) -> DeltaResult<Replay> {
    let raw = gzip_decompress(gz)?;
    let text = String::from_utf8(raw).map_err(|e| err(format!("replay text is not UTF-8: {e}")))?;
    let mut lines = text.lines();
    match lines.next() {
        Some("MJREPLAY1") => {}
        other => {
            return Err(err(format!(
                "replay header line is {other:?}, expected \"MJREPLAY1\""
            )));
        }
    }
    let mut version: Option<u32> = None;
    let mut body_id: Option<String> = None;
    let mut inherit = Record::new();
    let mut start_state_blob: Option<Vec<u8>> = None;
    let mut body: Option<Vec<u8>> = None;
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| err(format!("replay line {line:?} has no '='")))?;
        match key {
            "replay_version" => {
                version = Some(
                    value
                        .parse::<u32>()
                        .map_err(|_| err(format!("replay_version {value:?} does not parse")))?,
                );
            }
            "body_id" => body_id = Some(value.to_string()),
            "start_state" => {
                // Defer parsing the blob until after the version
                // gate below: the blob is version-interpreted, so a
                // replay of any other version must meet the named
                // version refusal, never a blob parse error.
                start_state_blob = Some(b64_decode(value)?);
            }
            "body" => body = Some(b64_decode(value)?),
            _ => {
                if let Some(name) = key.strip_prefix("inherit.") {
                    if name.is_empty() {
                        return Err(err("replay inherit key is empty"));
                    }
                    inherit.insert(name.to_string(), decode_inherit_value(value)?);
                } else {
                    return Err(err(format!("unknown replay header key {key:?}")));
                }
            }
        }
    }
    let version = version.ok_or_else(|| err("replay carries no replay_version"))?;
    if version < REPLAY_VERSION {
        return Err(err(format!(
            "replay version {version} is below the minimum playable version \
             {REPLAY_VERSION}; refusing to load"
        )));
    }
    if version > REPLAY_VERSION {
        return Err(err(format!(
            "replay version {version} is newer than the supported version \
             {REPLAY_VERSION}; refusing to load"
        )));
    }
    let start_state = match start_state_blob {
        Some(blob) => decode_blob(&blob)?,
        None => return Err(err("replay carries no start_state")),
    };
    let body = body.ok_or_else(|| err("replay carries no body"))?;
    let replay = Replay {
        inherit,
        start_state,
        body,
    };
    let declared = body_id.ok_or_else(|| err("replay carries no body_id"))?;
    let computed = replay.body_id();
    if declared != computed {
        return Err(err(format!(
            "replay body id mismatch: header {declared} != computed {computed}"
        )));
    }
    Ok(replay)
}

/// Validate a rotation stamp in `yyyyMMdd_HHmmss` form.
fn check_stamp(stamp: &str) -> DeltaResult<()> {
    let ok = stamp.len() == 15
        && stamp.as_bytes()[8] == b'_'
        && stamp
            .bytes()
            .enumerate()
            .all(|(i, b)| i == 8 || b.is_ascii_digit());
    if ok {
        Ok(())
    } else {
        Err(err(format!(
            "replay stamp {stamp:?} is not in yyyyMMdd_HHmmss form"
        )))
    }
}

/// The rotation file name for a stage at a stamp:
/// `sNN_<stamp>.detreplay.gz`, or `mushoku_<stamp>...` for
/// stage 20.
pub fn replay_rotation_name(stage: u32, stamp: &str) -> DeltaResult<String> {
    check_stamp(stamp)?;
    if stage == 20 {
        Ok(format!("mushoku_{stamp}{REPLAY_EXT}"))
    } else {
        Ok(format!("s{stage:02}_{stamp}{REPLAY_EXT}"))
    }
}

/// Which best-slot a best file belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BestKind {
    /// Best time (`best_sNN_time...`), normal stages.
    Time,
    /// Best acme (`best_sNN_acme...`), normal stages.
    Acme,
    /// The single best slot B, stage 20 only.
    Best,
}

/// The best-file name for a stage. Stage 20 keeps only its
/// slot-B best; normal stages keep time/acme bests. Asking for
/// the other shape is refused by name.
pub fn replay_best_name(stage: u32, kind: BestKind) -> DeltaResult<String> {
    match (stage == 20, kind) {
        (true, BestKind::Best) => Ok(format!("best_mushoku{REPLAY_EXT}")),
        (true, _) => Err(err("stage 20 (mushoku) keeps a single best slot B; \
             time/acme best files are a normal-stage shape")),
        (false, BestKind::Best) => Err(err("the single best slot B is a stage-20 shape; \
             normal stages keep time/acme best files")),
        (false, BestKind::Time) => Ok(format!("best_s{stage:02}_time{REPLAY_EXT}")),
        (false, BestKind::Acme) => Ok(format!("best_s{stage:02}_acme{REPLAY_EXT}")),
    }
}

fn rotation_group(name: &str) -> Option<String> {
    if !name.ends_with(REPLAY_EXT) || name.starts_with("best_") {
        return None;
    }
    let stem = name.strip_suffix(REPLAY_EXT)?;
    // Rotation names are `<group>_yyyyMMdd_HHmmss`: the group
    // is the stage prefix (`sNN`, or `mushoku` for stage 20).
    let parts: Vec<&str> = stem.split('_').collect();
    if parts.len() != 3 {
        return None;
    }
    let (group, date, time) = (parts[0], parts[1], parts[2]);
    let date_ok = date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit());
    let time_ok = time.len() == 6 && time.bytes().all(|b| b.is_ascii_digit());
    if !date_ok || !time_ok || group.is_empty() {
        return None;
    }
    Some(group.to_string())
}

/// From a directory's file names, the rotation files that
/// retention should delete: per stage group, all but the
/// newest `keep` (names sort chronologically). Pure, so the
/// retention rule is testable without a filesystem.
#[must_use]
pub fn retention_prune(names: &[String], keep: usize) -> Vec<String> {
    let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for name in names {
        if let Some(group) = rotation_group(name) {
            groups.entry(group).or_default().push(name.clone());
        }
    }
    let mut doomed: Vec<String> = Vec::new();
    for (_, mut files) in groups {
        files.sort();
        if files.len() > keep {
            doomed.extend(files.drain(..files.len() - keep));
        }
    }
    doomed.sort();
    doomed
}

/// Enforce rotation retention in a replay directory: delete
/// all but the newest `keep` rotation files per stage and
/// return the removed paths.
pub fn enforce_replay_retention(dir: &Path, keep: usize) -> DeltaResult<Vec<PathBuf>> {
    let mut names: Vec<String> = Vec::new();
    let entries = fs::read_dir(dir).map_err(|e| err(format!("scan replay dir: {e}")))?;
    for entry in entries {
        let entry = entry.map_err(|e| err(format!("scan replay dir: {e}")))?;
        names.push(entry.file_name().to_string_lossy().into_owned());
    }
    let mut removed = Vec::new();
    for name in retention_prune(&names, keep) {
        let path = dir.join(&name);
        fs::remove_file(&path).map_err(|e| err(format!("prune replay {name}: {e}")))?;
        removed.push(path);
    }
    Ok(removed)
}

// ----------------------------------------------------------------
// The `.autoplay/` directory (enumeration §2d/§2f): 10 named
// files beside the game, plus the DetChecksum event lines
// appended to its `event.log`.
// ----------------------------------------------------------------

/// The AutoPlay directory name (beside the game data path).
pub const AUTOPLAY_DIR_NAME: &str = ".autoplay";

/// The 10 named files of the `.autoplay/` directory.
pub const AUTOPLAY_FILES: [&str; 10] = [
    "input.txt",
    "autoplay_unlock.txt",
    "input_rec.txt",
    "event.log",
    "run_trace.txt",
    "anchor_state.txt",
    "battle_state.txt",
    "enemy_state.txt",
    "state.json",
    "config.json",
];

/// The AutoPlay directory for a game data path:
/// `<dataPath>/../.autoplay/`.
#[must_use]
pub fn autoplay_dir(data_path: &Path) -> PathBuf {
    match data_path.parent() {
        Some(parent) => parent.join(AUTOPLAY_DIR_NAME),
        None => PathBuf::from(AUTOPLAY_DIR_NAME),
    }
}

/// One DetChecksum sample (enumeration §2f): emitted in
/// deterministic mode every 10 logic frames. The line format
/// below is the estate form of the enumerated fields.
#[derive(Debug, Clone, PartialEq)]
pub struct DetChecksumSample {
    /// Player position (formatted F4 in the line).
    pub player_pos: (f64, f64),
    /// Active-enemy count.
    pub active_enemies: i64,
    /// Enemy position hash (x31/+7 fold in the original).
    pub enemy_pos_hash: i64,
    /// Sum of enemy HP.
    pub sum_hp: i64,
    /// Sum of enemy attack-wait.
    pub sum_attack_wait: i64,
    /// `GameRng.StateRaw`.
    pub rng_state_raw: u64,
    /// Field loop counter (formatted F6 in the line).
    pub field_loop_counter: f64,
    /// Acme experience.
    pub acme_exp: i64,
    /// Break counter.
    pub break_counter: i64,
}

impl DetChecksumSample {
    /// The `DET_CHECKSUM` event-log line.
    #[must_use]
    pub fn to_line(&self) -> String {
        format!(
            "DET_CHECKSUM pos={:.4},{:.4} enemies={} ehash={} sum_hp={} \
             sum_wait={} rng={} loop={:.6} acme_exp={} breaks={}",
            self.player_pos.0,
            self.player_pos.1,
            self.active_enemies,
            self.enemy_pos_hash,
            self.sum_hp,
            self.sum_attack_wait,
            self.rng_state_raw,
            self.field_loop_counter,
            self.acme_exp,
            self.break_counter,
        )
    }
}

/// The `DET_BEAT` event-log line (BGM beat index/time/id).
#[must_use]
pub fn det_beat_line(beat_index: i64, beat_time: f64, beat_id: &str) -> String {
    format!("DET_BEAT index={beat_index} time={beat_time:.4} id={beat_id}")
}

/// The `DET_HOLE` event-log line (hole/zoom/menu/control
/// state bits, carried as the raw bit set).
#[must_use]
pub fn det_hole_line(state_bits: u64) -> String {
    format!("DET_HOLE state={state_bits}")
}

// ----------------------------------------------------------------
// Replay sharing (enumeration §2g): `replay_share_index.json`
// in the save path (entries gated at replay version 34),
// marker files in the shared replay directory, `.part`
// download staging, and upload staging names.
// ----------------------------------------------------------------

/// The replay-share index file name in the save path.
pub const SHARE_INDEX_FILE: &str = "replay_share_index.json";

/// The versioned fallback index name:
/// `replay_share_index_v<n>.json`.
#[must_use]
pub fn share_index_fallback_name(n: u32) -> String {
    format!("replay_share_index_v{n}.json")
}

/// One replay-share index entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareIndexEntry {
    /// The shared replay's file name.
    pub file: String,
    /// The entry's own replay version (gated at 34).
    pub replay_ver: u32,
    /// The shared replay's body id.
    pub body_id: String,
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Serialise the share index (estate JSON shape:
/// `{"entries":[{file, replay_ver, body_id}, ...]}`).
#[must_use]
pub fn share_index_json(entries: &[ShareIndexEntry]) -> String {
    let mut out = String::from("{\"entries\":[");
    for (i, e) in entries.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"file\":\"{}\",\"replay_ver\":{},\"body_id\":\"{}\"}}",
            json_escape(&e.file),
            e.replay_ver,
            json_escape(&e.body_id)
        ));
    }
    out.push_str("]}");
    out
}

struct JsonCursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl JsonCursor<'_> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn expect(&mut self, c: u8) -> DeltaResult<()> {
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&c) {
            self.pos += 1;
            Ok(())
        } else {
            Err(err(format!(
                "share index JSON: expected {:?} at byte {}",
                char::from(c),
                self.pos
            )))
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.bytes.get(self.pos).copied()
    }

    fn string(&mut self) -> DeltaResult<String> {
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            let c = *self
                .bytes
                .get(self.pos)
                .ok_or_else(|| err("share index JSON: unterminated string"))?;
            self.pos += 1;
            match c {
                b'"' => return Ok(out),
                b'\\' => {
                    let esc = *self
                        .bytes
                        .get(self.pos)
                        .ok_or_else(|| err("share index JSON: unterminated escape"))?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hex = self
                                .bytes
                                .get(self.pos..self.pos + 4)
                                .ok_or_else(|| err("share index JSON: truncated \\u escape"))?;
                            let hex = std::str::from_utf8(hex)
                                .map_err(|_| err("share index JSON: bad \\u escape"))?;
                            let code = u32::from_str_radix(hex, 16)
                                .map_err(|_| err("share index JSON: bad \\u escape"))?;
                            self.pos += 4;
                            out.push(
                                char::from_u32(code)
                                    .ok_or_else(|| err("share index JSON: bad \\u codepoint"))?,
                            );
                        }
                        _ => return Err(err("share index JSON: unknown escape")),
                    }
                }
                _ => {
                    // Re-decode the UTF-8 sequence from this byte.
                    let start = self.pos - 1;
                    let len = if c < 0x80 {
                        1
                    } else if c >= 0xF0 {
                        4
                    } else if c >= 0xE0 {
                        3
                    } else {
                        2
                    };
                    let seq = self
                        .bytes
                        .get(start..start + len)
                        .ok_or_else(|| err("share index JSON: truncated UTF-8"))?;
                    out.push_str(
                        std::str::from_utf8(seq)
                            .map_err(|_| err("share index JSON: invalid UTF-8"))?,
                    );
                    self.pos = start + len;
                }
            }
        }
    }

    fn u32(&mut self) -> DeltaResult<u32> {
        self.skip_ws();
        let start = self.pos;
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(err("share index JSON: expected a number"));
        }
        let text = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| err("share index JSON: bad number"))?;
        text.parse::<u32>()
            .map_err(|_| err(format!("share index JSON: number {text:?} out of range")))
    }
}

/// Parse a share index; every entry's `replay_ver` is gated
/// at [`REPLAY_VERSION`] and a mismatch is refused by name.
pub fn parse_share_index(text: &str) -> DeltaResult<Vec<ShareIndexEntry>> {
    let mut cur = JsonCursor {
        bytes: text.as_bytes(),
        pos: 0,
    };
    let mut entries: Vec<ShareIndexEntry> = Vec::new();
    cur.expect(b'{')?;
    loop {
        let key = cur.string()?;
        cur.expect(b':')?;
        if key != "entries" {
            return Err(err(format!("unknown share index key {key:?}")));
        }
        cur.expect(b'[')?;
        if cur.peek() != Some(b']') {
            loop {
                cur.expect(b'{')?;
                let mut file: Option<String> = None;
                let mut replay_ver: Option<u32> = None;
                let mut body_id: Option<String> = None;
                loop {
                    let k = cur.string()?;
                    cur.expect(b':')?;
                    match k.as_str() {
                        "file" => file = Some(cur.string()?),
                        "replay_ver" => replay_ver = Some(cur.u32()?),
                        "body_id" => body_id = Some(cur.string()?),
                        _ => {
                            return Err(err(format!("unknown share index entry key {k:?}")));
                        }
                    }
                    if cur.peek() == Some(b',') {
                        cur.expect(b',')?;
                    } else {
                        break;
                    }
                }
                cur.expect(b'}')?;
                entries.push(ShareIndexEntry {
                    file: file.ok_or_else(|| err("share index entry is missing file"))?,
                    replay_ver: replay_ver
                        .ok_or_else(|| err("share index entry is missing replay_ver"))?,
                    body_id: body_id.ok_or_else(|| err("share index entry is missing body_id"))?,
                });
                if cur.peek() == Some(b',') {
                    cur.expect(b',')?;
                } else {
                    break;
                }
            }
        }
        cur.expect(b']')?;
        if cur.peek() == Some(b',') {
            cur.expect(b',')?;
        } else {
            break;
        }
    }
    cur.expect(b'}')?;
    cur.skip_ws();
    if cur.pos != text.len() {
        return Err(err("share index JSON has trailing bytes"));
    }
    for entry in &entries {
        if entry.replay_ver != REPLAY_VERSION {
            return Err(err(format!(
                "replay share entry {:?} has replay_ver {}; only {REPLAY_VERSION} is playable",
                entry.file, entry.replay_ver
            )));
        }
    }
    Ok(entries)
}

/// The marker files of the shared replay directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareMarker {
    /// `feedback_sent.txt`.
    FeedbackSent,
    /// `borrow_sent.txt`.
    BorrowSent,
}

impl ShareMarker {
    /// The marker's file name.
    #[must_use]
    pub const fn file_name(self) -> &'static str {
        match self {
            ShareMarker::FeedbackSent => "feedback_sent.txt",
            ShareMarker::BorrowSent => "borrow_sent.txt",
        }
    }
}

/// Whether a share marker is present in the shared directory.
#[must_use]
pub fn share_marker_present(shared_dir: &Path, marker: ShareMarker) -> bool {
    shared_dir.join(marker.file_name()).exists()
}

/// Write a share marker (an empty file) and return its path.
pub fn write_share_marker(shared_dir: &Path, marker: ShareMarker) -> DeltaResult<PathBuf> {
    let path = shared_dir.join(marker.file_name());
    fs::write(&path, b"").map_err(|e| err(format!("write share marker: {e}")))?;
    Ok(path)
}

/// The `.part` staging name for a download in progress.
#[must_use]
pub fn download_part_name(file_name: &str) -> String {
    format!("{file_name}.part")
}

/// The upload staging name in the temp cache:
/// `replay_share_upload_<ticks>.detreplay.gz`.
#[must_use]
pub fn upload_staging_name(ticks: i64) -> String {
    format!("replay_share_upload_{ticks}{REPLAY_EXT}")
}

// ----------------------------------------------------------------
// External save backup (enumeration §2h): a whole-slot copy
// to `SaveBackup/` (or `SaveBackup_dev/`) outside the save
// path, rotated as `latest/` via `_tmp`/`_old` staging,
// Run.dat excluded, 60 s minimum interval, dirty-flag driven.
// ----------------------------------------------------------------

/// The external backup directory name.
pub const SAVE_BACKUP_DIR: &str = "SaveBackup";
/// The external backup directory name on dev versions.
pub const SAVE_BACKUP_DIR_DEV: &str = "SaveBackup_dev";
/// The minimum interval between external backups, in seconds.
pub const BACKUP_MIN_INTERVAL_SECS: u64 = 60;

/// What an external-backup attempt did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackupOutcome {
    /// The backup was taken; the value is the `latest/` path.
    Done(PathBuf),
    /// Skipped: the last backup is younger than the minimum
    /// interval.
    SkippedTooSoon,
    /// Skipped: the slot is not dirty.
    SkippedClean,
}

fn copy_slot_excluding_run(src: &Path, dst: &Path) -> DeltaResult<()> {
    fs::create_dir_all(dst).map_err(|e| err(format!("create backup dir: {e}")))?;
    let entries = fs::read_dir(src).map_err(|e| err(format!("read slot dir: {e}")))?;
    for entry in entries {
        let entry = entry.map_err(|e| err(format!("read slot dir: {e}")))?;
        let from = entry.path();
        let name = entry.file_name();
        if name == "Run.dat" {
            continue;
        }
        let to = dst.join(&name);
        if from.is_dir() {
            copy_slot_excluding_run(&from, &to)?;
        } else {
            fs::copy(&from, &to).map_err(|e| err(format!("copy backup file: {e}")))?;
        }
    }
    Ok(())
}

fn remove_dir_if_exists(path: &Path) -> DeltaResult<()> {
    if path.exists() {
        fs::remove_dir_all(path).map_err(|e| err(format!("remove backup dir: {e}")))?;
    }
    Ok(())
}

/// Take the external backup of a slot, honouring the dirty
/// flag and the 60 s minimum interval (`secs_since_last` is
/// the caller's clock reading; `None` means no prior backup).
pub fn external_backup(
    slot: &Path,
    backup_parent: &Path,
    dev: bool,
    dirty: bool,
    secs_since_last: Option<u64>,
) -> DeltaResult<BackupOutcome> {
    if !dirty {
        return Ok(BackupOutcome::SkippedClean);
    }
    if let Some(secs) = secs_since_last {
        if secs < BACKUP_MIN_INTERVAL_SECS {
            return Ok(BackupOutcome::SkippedTooSoon);
        }
    }
    let root = backup_parent.join(if dev {
        SAVE_BACKUP_DIR_DEV
    } else {
        SAVE_BACKUP_DIR
    });
    fs::create_dir_all(&root).map_err(|e| err(format!("create backup root: {e}")))?;
    let tmp = root.join("_tmp");
    let old = root.join("_old");
    let latest = root.join("latest");
    remove_dir_if_exists(&tmp)?;
    copy_slot_excluding_run(slot, &tmp)?;
    remove_dir_if_exists(&old)?;
    if latest.exists() {
        fs::rename(&latest, &old).map_err(|e| err(format!("rotate backup latest: {e}")))?;
    }
    fs::rename(&tmp, &latest).map_err(|e| err(format!("promote backup tmp: {e}")))?;
    remove_dir_if_exists(&old)?;
    Ok(BackupOutcome::Done(latest))
}
