//! Pass-3 adaptation of the Maji_Iki 0.551 replay-file and
//! replay-share cores (comprehension map:
//! `MAJI-0551-COMPREHENSION-PASS3-20261227.md`).
//!
//! Scope: the `ReplayFiles` header grammar, best-slot policy,
//! and share text transforms; the `ReplayShareIndex` entry
//! filter; and the `ReplayShare` rank arithmetic, candidate
//! ranking, defeat/borrow bookkeeping, sent-set format, and
//! text-tag substitution — all over host-supplied values.
//!
//! The gzip/file/directory shells and the HTTP fetch machinery
//! stay with the host (the gzip codec and body-id already live
//! in `formats0551`); per-item dispositions are in the crate
//! ledger.

use std::collections::HashSet;

use crate::formats0551::{replay_body_id, replay_body_lines};

/// The replay format version this build plays (`ViewerStage` /
/// `IsPlayableVer`'s constant).
pub const PLAYABLE_REPLAY_VER: i32 = 34;

// ---------------------------------------------------------------------
// ReplayFiles: header grammar + policies.
// ---------------------------------------------------------------------

/// A parsed replay header (`ReplayFiles.Info`'s parsed surface),
/// with the original's field defaults. Absent string keys read
/// as `""` here (the original leaves them null; every consumer
/// in scope compares against literals, where the two agree).
#[derive(Debug, Clone, PartialEq)]
pub struct ReplayHeader {
    pub build: String,
    pub replay_ver: i32,
    /// Default true; only the literal `"0"` clears it.
    pub bgm_floor_reset: bool,
    /// Default 20; a `stage` key applies only when positive.
    pub stage: i32,
    pub recorded_at: String,
    pub frames: i32,
    /// Default −1 (see `time_frames`).
    pub ta_frames: i32,
    pub floor: i32,
    pub cleared: bool,
    pub fuck: i32,
    pub score: i32,
    pub score_exp: i32,
    pub acme_max: i32,
    pub acme_max_exp: i32,
    pub seed: u32,
    pub reset_seed: u32,
    pub clear_rank: i32,
    pub inmon_lv: i32,
    pub hands: Vec<String>,
    pub zetcho: String,
    pub premium: i32,
    /// Default −1 when the key is absent or unparseable.
    pub loop_: i32,
    /// Default 1; values below 1 read as 1.
    pub tier: i32,
    pub id: String,
    pub data: String,
    pub dev_knobs: String,
    pub migrated_from: String,
    pub shared: bool,
    pub borrow: bool,
    pub seek_floor: i32,
    pub seek_boss: bool,
}

impl Default for ReplayHeader {
    fn default() -> Self {
        ReplayHeader {
            build: String::new(),
            replay_ver: 0,
            bgm_floor_reset: true,
            stage: 20,
            recorded_at: String::new(),
            frames: 0,
            ta_frames: -1,
            floor: 0,
            cleared: false,
            fuck: 0,
            score: -1,
            score_exp: -1,
            acme_max: -1,
            acme_max_exp: -1,
            seed: 0,
            reset_seed: 0,
            clear_rank: -1,
            inmon_lv: -1,
            hands: Vec::new(),
            zetcho: String::new(),
            premium: -1,
            loop_: -1,
            tier: 1,
            id: String::new(),
            data: String::new(),
            dev_knobs: String::new(),
            migrated_from: String::new(),
            shared: false,
            borrow: false,
            seek_floor: -1,
            seek_boss: true,
        }
    }
}

impl ReplayHeader {
    /// `TimeFrames`: the TA frame count when present, else the
    /// raw frame count.
    pub fn time_frames(&self) -> i32 {
        if self.ta_frames < 0 {
            self.frames
        } else {
            self.ta_frames
        }
    }
}

fn parse_i32(text: &str, slot: &mut i32) {
    // int.TryParse with an out slot: failure writes 0.
    *slot = text.parse::<i32>().unwrap_or(0);
}

fn parse_u32(text: &str, slot: &mut u32) {
    *slot = text.parse::<u32>().unwrap_or(0);
}

/// `ReadHeader` over decompressed text: parses the leading
/// `#key=value` lines (stopping at the first non-`#` line) into
/// a header. Lines without `=` are skipped.
pub fn parse_replay_header(text: &str) -> ReplayHeader {
    let mut info = ReplayHeader::default();
    for raw_line in text.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if !line.starts_with('#') {
            break;
        }
        let Some(eq) = line.find('=') else {
            continue;
        };
        if eq < 1 {
            continue;
        }
        let key = &line[1..eq];
        let value = &line[eq + 1..];
        match key {
            "build" => info.build = value.to_string(),
            "replay_ver" => parse_i32(value, &mut info.replay_ver),
            "bgm_floor_reset" => info.bgm_floor_reset = value != "0",
            "stage" => {
                if let Ok(v) = value.parse::<i32>() {
                    if v > 0 {
                        info.stage = v;
                    }
                }
            }
            "recorded_at" => info.recorded_at = value.to_string(),
            "frames" => parse_i32(value, &mut info.frames),
            "ta_frames" => parse_i32(value, &mut info.ta_frames),
            "floor" => parse_i32(value, &mut info.floor),
            "cleared" => info.cleared = value == "1",
            "fuck" => parse_i32(value, &mut info.fuck),
            "score" => parse_i32(value, &mut info.score),
            "score_exp" => parse_i32(value, &mut info.score_exp),
            "acme_max" => parse_i32(value, &mut info.acme_max),
            "acme_max_exp" => parse_i32(value, &mut info.acme_max_exp),
            "seed" => parse_u32(value, &mut info.seed),
            "reset_seed" => parse_u32(value, &mut info.reset_seed),
            "clear_rank" => parse_i32(value, &mut info.clear_rank),
            "inmon_lv" => parse_i32(value, &mut info.inmon_lv),
            "hands" => {
                info.hands = if value.is_empty() {
                    Vec::new()
                } else {
                    value.split(',').map(str::to_string).collect()
                };
            }
            "zetcho" => info.zetcho = value.to_string(),
            "premium" => parse_i32(value, &mut info.premium),
            "loop" => info.loop_ = value.parse::<i32>().unwrap_or(-1),
            "tier" => {
                info.tier = match value.parse::<i32>() {
                    Ok(v) if v >= 1 => v,
                    _ => 1,
                };
            }
            "id" => info.id = value.to_string(),
            "data" => info.data = value.to_string(),
            "dev_knobs" => info.dev_knobs = value.to_string(),
            "migrated_from" => info.migrated_from = value.to_string(),
            _ => {}
        }
    }
    info
}

/// `IsPlayableVer(ver)`: exactly the current version plays.
pub fn is_playable_ver(ver: i32) -> bool {
    ver == PLAYABLE_REPLAY_VER
}

/// `IsPlayable(info)`.
pub fn is_playable(info: &ReplayHeader) -> bool {
    is_playable_ver(info.replay_ver)
}

/// `CompareScore`: lexicographic over (level, exp).
pub fn compare_score(a_lv: i32, a_exp: i32, b_lv: i32, b_exp: i32) -> std::cmp::Ordering {
    a_lv.cmp(&b_lv).then(a_exp.cmp(&b_exp))
}

/// `BestKey(stage, slot)`.
pub fn best_key(stage: i32, slot: &str) -> String {
    format!("{stage}:{slot}")
}

/// A run result as `Write` reads it (`RunResult`'s used fields).
#[derive(Debug, Clone, Copy)]
pub struct RunResult {
    pub score: i32,
    pub score_exp: i32,
    pub cleared: bool,
    pub ta_frames: i32,
    pub acme_max: i32,
    pub acme_max_exp: i32,
}

/// One best-slot update `Write` performs (`CopyToBest`'s
/// arguments): the slot, and the new/old value descriptions for
/// the `REPLAY_BEST_UPDATE` event.
#[derive(Debug, Clone, PartialEq)]
pub struct BestUpdate {
    pub slot: &'static str,
    pub new_desc: String,
    pub old_desc: String,
}

/// The best-slot policy of `Write`: stage 20 updates only the
/// score slot `B`; other stages update the time slot `T` (on a
/// cleared, faster run) and the acme slot `A` (on a better acme
/// score) — both may fire for one write. The file copy itself
/// is the host's.
pub fn best_updates_for_write(
    stage: i32,
    run: &RunResult,
    best_b: Option<&ReplayHeader>,
    best_t: Option<&ReplayHeader>,
    best_a: Option<&ReplayHeader>,
) -> Vec<BestUpdate> {
    let mut out = Vec::new();
    if stage == 20 {
        let better = match best_b {
            None => true,
            Some(info) => {
                compare_score(run.score, run.score_exp, info.score, info.score_exp)
                    == std::cmp::Ordering::Greater
            }
        };
        if run.score >= 0 && better {
            out.push(BestUpdate {
                slot: "B",
                new_desc: format!("{}:{}", run.score, run.score_exp),
                old_desc: match best_b {
                    Some(info) => format!("{}:{}", info.score, info.score_exp),
                    None => "-".to_string(),
                },
            });
        }
        return out;
    }
    let t_better = match best_t {
        None => true,
        Some(info) => run.ta_frames < info.time_frames(),
    };
    if run.cleared && run.ta_frames > 0 && t_better {
        out.push(BestUpdate {
            slot: "T",
            new_desc: run.ta_frames.to_string(),
            old_desc: match best_t {
                Some(info) => info.time_frames().to_string(),
                None => "-".to_string(),
            },
        });
    }
    let a_better = match best_a {
        None => true,
        Some(info) => {
            compare_score(
                run.acme_max,
                run.acme_max_exp,
                info.acme_max,
                info.acme_max_exp,
            ) == std::cmp::Ordering::Greater
        }
    };
    if run.acme_max >= 0 && a_better {
        out.push(BestUpdate {
            slot: "A",
            new_desc: format!("{}:{}", run.acme_max, run.acme_max_exp),
            old_desc: match best_a {
                Some(info) => format!("{}:{}", info.acme_max, info.acme_max_exp),
                None => "-".to_string(),
            },
        });
    }
    out
}

/// `ForSlot(stage, slot)`: `B`/`T`/`A` resolve through the
/// best table; a numeric slot is a 1-based index into the
/// stage's list. Returns an index into `best`/`list` as
/// `(is_best, index)`.
pub fn for_slot(slot: &str, best: &[ReplayHeader], list: &[ReplayHeader]) -> Option<(bool, usize)> {
    match slot {
        "B" | "T" | "A" => {
            let idx = match slot {
                "B" => 0,
                "T" => 1,
                _ => 2,
            };
            if idx < best.len() {
                Some((true, idx))
            } else {
                None
            }
        }
        _ => {
            let n: i32 = slot.parse().ok()?;
            if n < 1 || n as usize > list.len() {
                return None;
            }
            Some((false, (n - 1) as usize))
        }
    }
}

/// `IsDevDataRecord(info)`: a record from a dev build whose
/// data mode is not `"product"`.
pub fn is_dev_data_record(info: &ReplayHeader, build_is_dev: bool) -> bool {
    build_is_dev && info.data != "product"
}

/// The id check shared by `ImportShared` and `ExportForShare`:
/// the header's `#id=` (when present) must equal the body id
/// recomputed from the text.
pub fn verify_replay_id(text: &str, header_id: &str) -> bool {
    let computed = replay_body_id(&replay_body_lines(text));
    header_id.is_empty() || header_id == computed
}

/// Why an `ExportForShare` transform failed (the original logs
/// `REPLAY_SHARE_EXPORT_FAIL` with these reasons).
#[derive(Debug, Clone, PartialEq)]
pub enum ExportFail {
    DevData,
    IdMismatch,
    StartState,
    SelfCheck,
}

/// `ExportForShare`'s text transform: drops empty and `#id=`
/// lines, inserts `#id=<body id>` before the `#start_state=`
/// line (or the first body line, or at the end), replaces the
/// start-state payload through the host's strip function, and
/// self-checks the result (recomputed id unchanged, and the
/// stripped start state's clabo id — read through the host's
/// peek — empty). The gzip write is the host's.
pub fn export_for_share_text(
    text: &str,
    header: &ReplayHeader,
    allow_dev_data: bool,
    build_is_dev: bool,
    strip_start_state: &dyn Fn(&str) -> Option<String>,
    peek_clabo_id: &dyn Fn(&str) -> Option<String>,
) -> Result<String, ExportFail> {
    if is_dev_data_record(header, build_is_dev) && !allow_dev_data {
        return Err(ExportFail::DevData);
    }
    let body_id = replay_body_id(&replay_body_lines(text));
    if !header.id.is_empty() && header.id != body_id {
        return Err(ExportFail::IdMismatch);
    }
    let mut out = String::new();
    let mut inserted = false;
    for line in text.split('\n') {
        if line.is_empty() || line.starts_with("#id=") {
            continue;
        }
        if let Some(payload) = line.strip_prefix("#start_state=") {
            if !inserted {
                out.push_str(&format!("#id={body_id}\n"));
                inserted = true;
            }
            let stripped = strip_start_state(payload).ok_or(ExportFail::StartState)?;
            out.push_str(&format!("#start_state={stripped}\n"));
        } else {
            if !line.starts_with('#') && !inserted {
                out.push_str(&format!("#id={body_id}\n"));
                inserted = true;
            }
            out.push_str(line);
            out.push('\n');
        }
    }
    if !inserted {
        out.push_str(&format!("#id={body_id}\n"));
    }
    // Self-check: the rebuilt text's body id must be unchanged,
    // and a present start state must peek an empty clabo id.
    let out_id = replay_body_id(&replay_body_lines(&out));
    let mut clabo_left = false;
    for line in out.split('\n') {
        if let Some(payload) = line.strip_prefix("#start_state=") {
            clabo_left = peek_clabo_id(payload)
                .map(|s| !s.is_empty())
                .unwrap_or(true);
            break;
        }
    }
    if out_id != body_id || clabo_left {
        return Err(ExportFail::SelfCheck);
    }
    Ok(out)
}

/// The `WriteMigrated` inherit set (19 header keys whose values
/// a migration takes from the source file).
pub static MIGRATE_INHERIT: [&str; 19] = [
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

/// `WriteMigrated`'s text transform: rebuilds `new_text` taking
/// inherit-set header values from `src_text` whenever the
/// source carries them, appends `#migrated_from=<source id>`
/// after the `#id=` line, and self-checks the body id. Returns
/// the rebuilt text and its id; the gzip write is the host's.
pub fn write_migrated_text(new_text: &str, src_text: &str) -> Option<(String, String)> {
    // Source header map (leading # lines; stop at first body line).
    let mut source: Vec<(String, String)> = Vec::new();
    for raw_line in src_text.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if !line.starts_with('#') {
            if !line.is_empty() {
                break;
            }
            continue;
        }
        if let Some(eq) = line.find('=') {
            if eq > 1 {
                source.push((line[1..eq].to_string(), line[eq + 1..].to_string()));
            }
        }
    }
    let source_id = match source.iter().rev().find(|(k, _)| k == "id") {
        Some((_, v)) if !v.is_empty() => v.clone(),
        _ => replay_body_id(&replay_body_lines(src_text)),
    };
    let inherit: HashSet<&str> = MIGRATE_INHERIT.iter().copied().collect();
    let mut out = String::new();
    let mut out_id = String::new();
    for line in new_text.split('\n') {
        if line.is_empty() {
            continue;
        }
        if line.starts_with('#') {
            let key = match line.find('=') {
                Some(eq) if eq > 1 => &line[1..eq],
                _ => "",
            };
            if !key.is_empty() && inherit.contains(key) {
                if let Some((_, v)) = source.iter().rev().find(|(k, _)| k == key) {
                    out.push_str(&format!("#{key}={v}\n"));
                    continue;
                }
            }
            out.push_str(line);
            out.push('\n');
            if key == "id" {
                if let Some(eq) = line.find('=') {
                    out_id = line[eq + 1..].to_string();
                }
                out.push_str(&format!("#migrated_from={source_id}\n"));
            }
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    let computed = replay_body_id(&replay_body_lines(&out));
    if out_id.is_empty() || computed != out_id {
        return None;
    }
    Some((out, out_id))
}

// ---------------------------------------------------------------------
// ReplayShareIndex: entry shape + the Load filter pipeline.
// ---------------------------------------------------------------------

/// One share-index entry (`ReplayShareIndex.Entry`), with the
/// original's field defaults.
#[derive(Debug, Clone, PartialEq)]
pub struct ShareEntry {
    pub id: String,
    pub replay_ver: i32,
    pub stage: i32,
    pub clear_rank: i32,
    pub cleared: i32,
    pub floor: i32,
    pub frames: i32,
    pub ta_frames: i32,
    pub inmon_lv: i32,
    pub hands: Vec<String>,
    pub zetcho: String,
    pub premium: i32,
    pub loop_: i32,
    pub tier: i32,
    pub size: i32,
    pub recorded_at: String,
    pub official: i32,
    pub helpful: i32,
    pub unhelpful: i32,
    pub desync: i32,
    pub hidden: i32,
}

impl Default for ShareEntry {
    fn default() -> Self {
        ShareEntry {
            id: String::new(),
            replay_ver: 0,
            stage: 0,
            clear_rank: -1,
            cleared: 0,
            floor: 0,
            frames: 0,
            ta_frames: -1,
            inmon_lv: 0,
            hands: Vec::new(),
            zetcho: String::new(),
            premium: 0,
            loop_: -1,
            tier: 1,
            size: 0,
            recorded_at: String::new(),
            official: 0,
            helpful: 0,
            unhelpful: 0,
            desync: 0,
            hidden: 0,
        }
    }
}

impl ShareEntry {
    /// `TimeFrames`: TA frames when present, else raw frames.
    pub fn time_frames(&self) -> i32 {
        if self.ta_frames < 0 {
            self.frames
        } else {
            self.ta_frames
        }
    }
}

/// The entry-filter pipeline of `ReplayShareIndex.Load`: a file
/// whose declared version is not playable is skipped whole
/// (the host logs `REPLAY_SHARE_INDEX_VER_SKIP`); per entry the
/// effective version is the entry's own when non-zero else the
/// file's, and unplayable, hidden, and empty-id entries are
/// skipped, deduped by id (first wins).
pub fn filter_index_entries(file_ver: i32, entries: &[ShareEntry]) -> (Vec<ShareEntry>, bool) {
    if !is_playable_ver(file_ver) {
        return (Vec::new(), true);
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for e in entries {
        let effective = if e.replay_ver != 0 {
            e.replay_ver
        } else {
            file_ver
        };
        if !is_playable_ver(effective) || e.hidden != 0 || e.id.is_empty() {
            continue;
        }
        if !seen.insert(e.id.clone()) {
            continue;
        }
        out.push(e.clone());
    }
    (out, false)
}

/// `Entries(stage)`: the cached entries for one stage, in load
/// order.
pub fn entries_for_stage(entries: &[ShareEntry], stage: i32) -> Vec<&ShareEntry> {
    entries.iter().filter(|e| e.stage == stage).collect()
}

/// `Count(stage)`.
pub fn count_for_stage(entries: &[ShareEntry], stage: i32) -> usize {
    entries.iter().filter(|e| e.stage == stage).count()
}

/// `VerOf(id)`: the entry's `replay_ver`, or the current
/// version (34) when no entry carries the id.
pub fn ver_of(entries: &[ShareEntry], id: &str) -> i32 {
    for e in entries {
        if e.id == id {
            return e.replay_ver;
        }
    }
    PLAYABLE_REPLAY_VER
}

// ---------------------------------------------------------------------
// ReplayShare: rank arithmetic + candidate ranking.
// ---------------------------------------------------------------------

/// The `Cal` surface the share rules read.
pub trait ShareCal {
    /// `GetDungeonData(stage)`: −1 when the stage has none.
    fn dungeon_data(&self, stage: i32) -> i32;
    /// `GetDungeonBossRankCount(stage)`.
    fn boss_rank_count(&self, stage: i32) -> i32;
    /// `GetShelfTier(stage)`.
    fn shelf_tier(&self, stage: i32) -> i32;
    /// `GetTierBossRank(stage, tier)`.
    fn tier_boss_rank(&self, stage: i32, tier: i32) -> i32;
    /// `GetTierBossFloorStep(stage)`.
    fn tier_boss_floor_step(&self, stage: i32) -> i32;
    /// `GetReplayLoopPattern(loop)`.
    fn replay_loop_pattern(&self, loop_: i32) -> i32;
}

/// The player's share-relevant state.
#[derive(Debug, Clone)]
pub struct ShareSaveView<'a> {
    pub inmon_lv: i32,
    pub loop_counter: i32,
    pub unlocked_hands: &'a [String],
    pub my_premium: i32,
    pub my_loop_pattern: i32,
}

/// An event-log line as `(name, key/value pairs)` for the host.
pub type ShareEvent = (&'static str, Vec<(&'static str, String)>);

/// `IsNormalStage(stage)`: stages 1–4.
pub fn is_normal_stage(stage: i32) -> bool {
    (1..=4).contains(&stage)
}

/// `Rank(stage)`: the dungeon clear rank, −1 without data.
pub fn share_rank(cal: Option<&dyn ShareCal>, stage: i32) -> i32 {
    let Some(cal) = cal else { return -1 };
    let data = cal.dungeon_data(stage);
    if data >= 0 { data / 10 } else { -1 }
}

/// `MaxRank(stage)`.
pub fn share_max_rank(cal: Option<&dyn ShareCal>, stage: i32) -> i32 {
    match cal {
        None => 0,
        Some(cal) => cal.boss_rank_count(stage),
    }
}

/// `ShelfTier(stage)`: 1 without Cal.
pub fn share_shelf_tier(cal: Option<&dyn ShareCal>, stage: i32) -> i32 {
    match cal {
        None => 1,
        Some(cal) => cal.shelf_tier(stage),
    }
}

/// `RankFor(stage)`: the tier boss rank on tier shelves, else
/// the plain rank.
pub fn share_rank_for(cal: Option<&dyn ShareCal>, stage: i32) -> i32 {
    let tier = share_shelf_tier(cal, stage);
    if tier > 1 {
        if let Some(cal) = cal {
            return cal.tier_boss_rank(stage, tier);
        }
    }
    share_rank(cal, stage)
}

/// `ClearRankAtRunEnd(stage)`: −1 for stage 20, negative
/// stages, or missing data.
pub fn clear_rank_at_run_end(cal: Option<&dyn ShareCal>, stage: i32) -> i32 {
    let Some(cal) = cal else { return -1 };
    if stage < 0 || stage == 20 {
        return -1;
    }
    let data = cal.dungeon_data(stage);
    if data >= 0 { data / 10 } else { -1 }
}

/// `EntryTier(e)`: at least 1.
pub fn entry_tier(e: &ShareEntry) -> i32 {
    e.tier.max(1)
}

/// `IsTierRuleRecord(e)`: records from replay_ver 25 on follow
/// the tier rules.
pub fn is_tier_rule_record(e: &ShareEntry) -> bool {
    e.replay_ver >= 25
}

/// `RecordRank(e, stage, tier)`: on tier 1 the record's clear
/// rank; on higher tiers, a cleared record's floor-derived
/// rank (1 + floor / step, capped at MaxRank + 1), else 0.
pub fn record_rank(cal: Option<&dyn ShareCal>, e: &ShareEntry, stage: i32, tier: i32) -> i32 {
    if tier <= 1 {
        return e.clear_rank;
    }
    let Some(cal) = cal else { return 0 };
    if e.cleared != 1 {
        return 0;
    }
    let step = cal.tier_boss_floor_step(stage);
    let derived = if step > 0 {
        1 + e.floor.max(0) / step
    } else {
        1
    };
    (share_max_rank(Some(cal), stage) + 1).min(derived)
}

/// `Need(stage)`: the rank a borrower must reach next.
pub fn share_need(cal: Option<&dyn ShareCal>, stage: i32) -> i32 {
    let rank = share_rank_for(cal, stage);
    (share_max_rank(cal, stage) + 1).min(if rank >= 0 { rank } else { 0 } + 1)
}

/// `LoopOk(e)`: non-tier-rule records and records at or below
/// the player's loop counter pass.
pub fn loop_ok(e: &ShareEntry, save: Option<&ShareSaveView>) -> bool {
    let Some(save) = save else { return true };
    if !is_tier_rule_record(e) || e.loop_ < 0 {
        return true;
    }
    e.loop_ <= save.loop_counter
}

/// `CanDo(e)`: the player meets the record's inmon level, loop,
/// and hand requirements.
pub fn can_do(e: &ShareEntry, save: Option<&ShareSaveView>) -> bool {
    let Some(save) = save else { return false };
    if e.inmon_lv > save.inmon_lv {
        return false;
    }
    if !loop_ok(e, Some(save)) {
        return false;
    }
    for hand in &e.hands {
        if !hand.is_empty() && !save.unlocked_hands.iter().any(|h| h == hand) {
            return false;
        }
    }
    true
}

/// `ReachesFloor(recordFloor, defeatFloor)`: vacuously true
/// unless both floors are meaningful.
pub fn reaches_floor(record_floor: i32, defeat_floor: i32) -> bool {
    if defeat_floor >= 2 && record_floor > 0 {
        return record_floor >= defeat_floor;
    }
    true
}

/// `InOfferRange(stage)`: 1 ≤ RankFor ≤ MaxRank.
pub fn in_offer_range(cal: Option<&dyn ShareCal>, stage: i32) -> bool {
    let rank = share_rank_for(cal, stage);
    rank >= 1 && rank <= share_max_rank(cal, stage)
}

/// `Candidates(stage)`: the shelf candidates for a stage —
/// tier-matching cleared records at or above the needed rank,
/// within the player's premium and loop pattern (tier-rule
/// records exempt from the pattern), with official records
/// dropped when any community record qualifies; sorted by
/// defeat-floor reach, tier-rule first, doable first, inmon
/// distance, helpfulness, time, and id.
pub fn share_candidates(
    entries: &[ShareEntry],
    stage: i32,
    cal: &dyn ShareCal,
    save: &ShareSaveView,
    seek_released: bool,
    defeat_floor: i32,
) -> Vec<ShareEntry> {
    let need = share_need(Some(cal), stage);
    let tier = share_shelf_tier(Some(cal), stage);
    let mut list: Vec<ShareEntry> = Vec::new();
    let mut any_community = false;
    for e in entries_for_stage(entries, stage) {
        if entry_tier(e) == tier
            && e.cleared == 1
            && record_rank(Some(cal), e, stage, tier) >= need
            && e.premium <= save.my_premium
            && (is_tier_rule_record(e) || cal.replay_loop_pattern(e.loop_) == save.my_loop_pattern)
        {
            if e.official == 0 {
                any_community = true;
            }
            list.push(e.clone());
        }
    }
    if any_community {
        list.retain(|e| e.official == 0);
    }
    let df = if seek_released { defeat_floor } else { -1 };
    let my_lv = save.inmon_lv;
    list.sort_by(|a, b| {
        let ra = reaches_floor(a.floor, df);
        let rb = reaches_floor(b.floor, df);
        if ra != rb {
            return if ra {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            };
        }
        let ta = is_tier_rule_record(a);
        let tb = is_tier_rule_record(b);
        if ta != tb {
            return if ta {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            };
        }
        let ca = can_do(a, Some(save));
        let cb = can_do(b, Some(save));
        if ca != cb {
            return if ca {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            };
        }
        let da = (a.inmon_lv - my_lv).abs();
        let db = (b.inmon_lv - my_lv).abs();
        if da != db {
            return da.cmp(&db);
        }
        if a.helpful != b.helpful {
            return b.helpful.cmp(&a.helpful);
        }
        if a.time_frames() != b.time_frames() {
            return a.time_frames().cmp(&b.time_frames());
        }
        a.id.cmp(&b.id)
    });
    list
}

// ---------------------------------------------------------------------
// ReplayShare: defeat bookkeeping.
// ---------------------------------------------------------------------

/// The defeat/borrow save state (`Save`'s share fields).
#[derive(Debug, Clone)]
pub struct DefeatState {
    pub last_defeat_stage: i32,
    /// −1 when no defeat floor is noted.
    pub last_defeat_floor: i32,
    pub last_defeat_kind: String,
    /// −1 none, 0 no boss seen, 1 boss seen.
    pub last_defeat_boss: i32,
    pub dungeon_defeat_streak: [i32; 5],
    pub boss_seen_this_floor: bool,
    pub notice_pending: bool,
}

impl Default for DefeatState {
    fn default() -> Self {
        DefeatState {
            last_defeat_stage: 0,
            last_defeat_floor: -1,
            last_defeat_kind: String::new(),
            last_defeat_boss: -1,
            dungeon_defeat_streak: [0; 5],
            boss_seen_this_floor: false,
            notice_pending: false,
        }
    }
}

/// What a defeat-bookkeeping call changed: events to log and
/// whether the save needs persisting (`SavePlaOk`).
#[derive(Debug, Clone, PartialEq)]
pub struct DefeatOutcome {
    pub events: Vec<ShareEvent>,
    pub save_dirty: bool,
}

impl DefeatState {
    /// `DefeatStreak(stage)`: 0 outside normal stages.
    pub fn defeat_streak(&self, stage: i32) -> i32 {
        if !is_normal_stage(stage) {
            return 0;
        }
        self.dungeon_defeat_streak[stage as usize]
    }

    /// `DefeatFloorFor(stage)`: the noted defeat floor for the
    /// current defeat stage, −1 when stale, stage-mismatched,
    /// or shallower than 2.
    pub fn defeat_floor_for(&self, stage: i32) -> i32 {
        if !is_normal_stage(stage) || stage != self.last_defeat_stage {
            return -1;
        }
        if self.last_defeat_floor < 2 {
            return -1;
        }
        self.last_defeat_floor
    }

    /// `NoteDefeatFloor(stage, floor, kind)`: records the
    /// defeat floor (floors below 1 read as −1) and whether a
    /// boss was seen on it; always emits its event.
    pub fn note_defeat_floor(&mut self, stage: i32, floor: i32, kind: &str) -> DefeatOutcome {
        let floor = if floor < 1 { -1 } else { floor };
        let boss = if floor < 1 {
            -1
        } else if self.boss_seen_this_floor {
            1
        } else {
            0
        };
        let mut dirty = false;
        if self.last_defeat_floor != floor
            || self.last_defeat_kind != kind
            || self.last_defeat_boss != boss
        {
            self.last_defeat_floor = floor;
            self.last_defeat_kind = kind.to_string();
            self.last_defeat_boss = boss;
            dirty = true;
        }
        DefeatOutcome {
            events: vec![(
                "REPLAY_SHARE_DEFEAT_FLOOR",
                vec![
                    ("stage", stage.to_string()),
                    ("floor", floor.to_string()),
                    ("kind", kind.to_string()),
                    ("boss", boss.to_string()),
                ],
            )],
            save_dirty: dirty,
        }
    }

    /// `ClearDefeatFloor(stage, reason)`: clears the noted
    /// floor when one is set.
    pub fn clear_defeat_floor(&mut self, stage: i32, reason: &str) -> DefeatOutcome {
        if self.last_defeat_floor < 0 {
            return DefeatOutcome {
                events: Vec::new(),
                save_dirty: false,
            };
        }
        self.last_defeat_floor = -1;
        self.last_defeat_kind = String::new();
        self.last_defeat_boss = -1;
        DefeatOutcome {
            events: vec![(
                "REPLAY_SHARE_DEFEAT_FLOOR_CLEAR",
                vec![("stage", stage.to_string()), ("reason", reason.to_string())],
            )],
            save_dirty: true,
        }
    }

    /// `NoteReturn(func, stage)`: the return-from-dungeon
    /// bookkeeping — a stage change moves the defeat stage (and
    /// clears the floor note for the return-processing func
    /// `帰還処理`); other funcs note the floor and grow the
    /// defeat streak. A replay in progress suppresses all of it.
    pub fn note_return(
        &mut self,
        func: &str,
        stage: i32,
        replay_active: bool,
        floor_num: i32,
    ) -> DefeatOutcome {
        self.notice_pending = false;
        let mut out = DefeatOutcome {
            events: Vec::new(),
            save_dirty: false,
        };
        if replay_active || !is_normal_stage(stage) {
            return out;
        }
        let stage_changed = self.last_defeat_stage != stage;
        if stage_changed {
            self.last_defeat_stage = stage;
            out.save_dirty = true;
        }
        if func != "帰還処理" {
            let noted = self.note_defeat_floor(stage, floor_num, func);
            out.events.extend(noted.events);
            out.save_dirty |= noted.save_dirty;
        } else if stage_changed {
            let cleared = self.clear_defeat_floor(stage, "stage_changed");
            out.events.extend(cleared.events);
            out.save_dirty |= cleared.save_dirty;
        }
        if func != "帰還処理" {
            self.dungeon_defeat_streak[stage as usize] += 1;
            out.save_dirty = true;
            out.events.push((
                "REPLAY_BORROW_STREAK",
                vec![
                    ("stage", stage.to_string()),
                    (
                        "streak",
                        self.dungeon_defeat_streak[stage as usize].to_string(),
                    ),
                    ("func", func.to_string()),
                ],
            ));
        }
        self.notice_pending = true;
        out
    }

    /// `SeekFloorFor(info)`: the floor a shared record should
    /// seek — the noted defeat floor when the record reaches
    /// it; a shallow record reports the skip event.
    pub fn seek_floor_for(&self, info: &ReplayHeader) -> (i32, Option<ShareEvent>) {
        if !info.shared {
            return (-1, None);
        }
        let target = self.defeat_floor_for(info.stage);
        if target < 2 {
            return (-1, None);
        }
        if info.floor > 0 && info.floor < target {
            return (
                -1,
                Some((
                    "REPLAY_SEEK_SKIP",
                    vec![
                        ("reason", "record_shallow".to_string()),
                        ("target_floor", target.to_string()),
                        ("record_floor", info.floor.to_string()),
                        ("id", info.id.clone()),
                    ],
                )),
            );
        }
        (target, None)
    }

    /// `ApplySeek(info)`: stamps the seek fields on a record —
    /// borrowed records and an unreleased seek feature never
    /// seek; the boss flag follows whether the last defeat had
    /// no boss noted.
    pub fn apply_seek(&self, info: &mut ReplayHeader, seek_released: bool) -> Option<ShareEvent> {
        let (floor, event) = if info.borrow || !seek_released {
            (-1, None)
        } else {
            self.seek_floor_for(info)
        };
        info.seek_floor = floor;
        info.seek_boss = self.last_defeat_boss != 0;
        event
    }
}

/// The `TakeUnlockNotice` decision.
#[derive(Debug, Clone, PartialEq)]
pub struct UnlockNotice {
    /// The notified-bits value after this call.
    pub notified_bits: i32,
    /// The `REPLAY_SHARE_OFFER` event data, when the notice was
    /// evaluated at all.
    pub event: Option<(i32, i32, i32, bool, bool, i32)>,
    /// Whether the unlock popup shows (first notice for the
    /// stage with candidates on offer).
    pub show_popup: bool,
}

/// `TakeUnlockNotice()`: consumes the pending notice; when the
/// shelf stage has candidates in offer range and its notified
/// bit is unset, the bit is set and the popup shows.
#[allow(clippy::too_many_arguments)]
pub fn take_unlock_notice(
    state: &mut DefeatState,
    replay_active: bool,
    shelf_stage: i32,
    in_offer: bool,
    candidates: i32,
    need: i32,
    tier: i32,
    notified_bits: i32,
) -> UnlockNotice {
    let mut out = UnlockNotice {
        notified_bits,
        event: None,
        show_popup: false,
    };
    if !state.notice_pending {
        return out;
    }
    state.notice_pending = false;
    if replay_active || shelf_stage < 1 {
        return out;
    }
    let count = if in_offer { candidates } else { 0 };
    let offer = count > 0;
    let bit = 1 << (shelf_stage - 1);
    let popup = offer && (notified_bits & bit) == 0;
    if popup {
        out.notified_bits = notified_bits | bit;
    }
    out.event = Some((shelf_stage, need, count, offer, popup, tier));
    out.show_popup = popup;
    out
}

// ---------------------------------------------------------------------
// ReplayShare: the borrow decision.
// ---------------------------------------------------------------------

/// Inputs to `OnBorrowPlayEnd`, with the rank values
/// precomputed by the rank helpers (for a non-normal stage the
/// original uses need −1, rank-for −1, tier 1).
#[derive(Debug, Clone)]
pub struct BorrowEndInput {
    pub id: String,
    pub handover: bool,
    pub cleared: bool,
    pub save_present: bool,
    pub still_playing: bool,
    pub stage: i32,
    pub clear_rank: i32,
    pub record_tier: i32,
    pub borrow_used_today: bool,
    pub rank_up_succeeds: bool,
    pub need: i32,
    pub rank_for: i32,
    pub shelf_tier: i32,
    pub max_rank: i32,
    pub dungeon_data: i32,
    pub current_borrowed_bits: i32,
    pub loop_counter: i32,
    pub loop_day: i32,
}

/// The `OnBorrowPlayEnd` outcome.
#[derive(Debug, Clone, PartialEq)]
pub enum BorrowEnd {
    /// Skipped with the named reason; the event is
    /// `REPLAY_BORROW_END_SKIP`.
    Skip {
        reason: &'static str,
        event: ShareEvent,
    },
    /// The borrow landed: rank up, stamp the borrowed bit and
    /// the loop/day, and send the borrow report.
    Done {
        borrowed_bits: i32,
        borrow_used_loop: i32,
        borrow_used_day: i32,
        event: ShareEvent,
    },
}

/// `OnBorrowPlayEnd(...)`: the skip checks run in the
/// original's exact order — handover, not_cleared, no_save,
/// still_playing, stage, tier, rank_range, record_rank,
/// used_today, then the rank-up attempt itself (no_rankup).
pub fn borrow_play_end(input: &BorrowEndInput) -> BorrowEnd {
    let skip = |reason: &'static str, full: bool| -> BorrowEnd {
        let mut kvs: Vec<(&'static str, String)> = vec![
            ("id", input.id.clone()),
            ("stage", input.stage.to_string()),
            ("reason", reason.to_string()),
            ("need", input.need.to_string()),
            ("clear_rank", input.clear_rank.to_string()),
        ];
        if full {
            kvs.push(("tier", input.shelf_tier.to_string()));
            kvs.push(("record_tier", input.record_tier.to_string()));
        }
        BorrowEnd::Skip {
            reason,
            event: ("REPLAY_BORROW_END_SKIP", kvs),
        }
    };
    if input.handover {
        return skip("handover", true);
    }
    if !input.cleared {
        return skip("not_cleared", true);
    }
    if !input.save_present {
        return skip("no_save", true);
    }
    if input.still_playing {
        return skip("still_playing", true);
    }
    if !is_normal_stage(input.stage) {
        return skip("stage", true);
    }
    if input.shelf_tier != 1 || input.record_tier != 1 {
        return skip("tier", true);
    }
    if input.rank_for < 1 || input.rank_for > input.max_rank {
        return skip("rank_range", true);
    }
    if input.clear_rank < input.need {
        return skip("record_rank", true);
    }
    if input.borrow_used_today {
        return skip("used_today", true);
    }
    if !input.rank_up_succeeds {
        return skip("no_rankup", false);
    }
    let bits = input.current_borrowed_bits | (1 << ((input.stage - 1) * 4 + (input.need - 1)));
    BorrowEnd::Done {
        borrowed_bits: bits,
        borrow_used_loop: input.loop_counter,
        borrow_used_day: input.loop_day,
        event: (
            "REPLAY_BORROW_DONE",
            vec![
                ("stage", input.stage.to_string()),
                ("rank", input.need.to_string()),
                ("id", input.id.clone()),
                ("dungeon_data", input.dungeon_data.to_string()),
                ("bits", bits.to_string()),
                ("tier", input.shelf_tier.to_string()),
            ],
        ),
    }
}

/// Inputs to `CanBorrowNow`.
#[derive(Debug, Clone)]
pub struct BorrowNowInput {
    pub present: bool,
    /// A replay or start-state application is running, or the
    /// save is in replay mode.
    pub replay_busy: bool,
    pub last_defeat_stage: i32,
    pub endpoint_empty: bool,
    pub defeat_streak: i32,
    pub borrow_used_today: bool,
    pub shelf_tier: i32,
    pub in_offer_range: bool,
    pub candidates_nonempty: bool,
}

/// `CanBorrowNow()`: every gate must pass — present, not busy,
/// a normal defeat stage, an endpoint configured, a defeat
/// streak running, the daily borrow unused, tier 1, in offer
/// range, and candidates waiting.
pub fn can_borrow_now(input: &BorrowNowInput) -> bool {
    input.present
        && !input.replay_busy
        && is_normal_stage(input.last_defeat_stage)
        && !input.endpoint_empty
        && input.defeat_streak >= 1
        && !input.borrow_used_today
        && input.shelf_tier == 1
        && input.in_offer_range
        && input.candidates_nonempty
}

// ---------------------------------------------------------------------
// ReplayShare: the sent-id sets (feedback / borrow).
// ---------------------------------------------------------------------

/// `IsSafeId(id)`: exactly 16 lowercase hex characters.
pub fn is_safe_id(id: &str) -> bool {
    id.len() == 16
        && id
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

/// The sent-set file reader (`FbSent`/`BorrowSent` load): one
/// id per line, trimmed, keeping only safe ids.
pub fn parse_sent_set(text: &str) -> HashSet<String> {
    let mut set = HashSet::new();
    for line in text.lines() {
        let line = line.trim();
        if is_safe_id(line) {
            set.insert(line.to_string());
        }
    }
    set
}

/// `MarkFeedback`/`MarkBorrowSent`'s set half: returns true
/// when the id was newly added (the host then appends
/// `id + "\n"` to the set's file).
pub fn mark_sent(set: &mut HashSet<String>, id: &str) -> bool {
    set.insert(id.to_string())
}

// ---------------------------------------------------------------------
// ReplayShare: display text helpers + tag substitution.
// ---------------------------------------------------------------------

/// `DisplayWidth(s)`: ASCII counts 1, everything else 2.
pub fn display_width(s: &str) -> usize {
    s.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum()
}

/// `ParseShelfRow(func)`: the menu func `みんなのリプレイ<n>`
/// with n in 1..=5 (digits only, no sign or spaces), else −1.
pub fn parse_shelf_row(func: &str) -> i32 {
    let Some(rest) = func.strip_prefix("みんなのリプレイ") else {
        return -1;
    };
    if rest.is_empty() || !rest.chars().all(|c| c.is_ascii_digit()) {
        return -1;
    }
    match rest.parse::<i32>() {
        Ok(n) if (1..=5).contains(&n) => n,
        _ => -1,
    }
}

/// `DumpPerStage(f)`: `1:v;2:v;3:v;4:v` over the normal
/// stages.
pub fn dump_per_stage(f: impl Fn(i32) -> i32) -> String {
    (1..=4)
        .map(|i| format!("{i}:{}", f(i)))
        .collect::<Vec<_>>()
        .join(";")
}

/// `ShelfColumnDump(f)` over precomputed candidate values: the
/// first five, comma-joined.
pub fn shelf_column_dump(values: &[i32]) -> String {
    values
        .iter()
        .take(5)
        .map(i32::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// The localised-text surface `ReplaceTags` and the row texts
/// read (`Cal.GetLocalText(key, 0)`).
pub trait ShareText {
    fn local(&self, key: &str) -> String;
}

/// `string.Format` over a localised template: `{0}`, `{1}`, …
/// replaced by the given arguments.
pub fn format_local(template: &str, args: &[String]) -> String {
    let mut out = template.to_string();
    for (i, arg) in args.iter().enumerate() {
        out = out.replace(&format!("{{{i}}}"), arg);
    }
    out
}

/// The `[SHAREn]` row title: inmon level, floor, and the run
/// time as minutes:seconds.
pub fn share_row_title(e: &ShareEntry, texts: &dyn ShareText) -> String {
    let total_minutes = e.time_frames() / 60;
    format_local(
        &texts.local("replay_share_row_title"),
        &[
            e.inmon_lv.to_string(),
            e.floor.to_string(),
            (total_minutes / 60).to_string(),
            format!("{:02}", total_minutes % 60),
        ],
    )
}

/// `RowDiffText(e)`: the "can do" text when the player meets
/// the record, else the level gap and missing-hand count
/// joined by a full-width space.
pub fn row_diff_text(e: &ShareEntry, save: &ShareSaveView, texts: &dyn ShareText) -> String {
    if can_do(e, Some(save)) {
        return texts.local("replay_share_row_can");
    }
    let mut text = String::new();
    let lv_gap = e.inmon_lv - save.inmon_lv;
    if lv_gap > 0 {
        text = format_local(
            &texts.local("replay_share_row_lv_diff"),
            &[lv_gap.to_string()],
        );
    }
    let missing = e
        .hands
        .iter()
        .filter(|h| !h.is_empty() && !save.unlocked_hands.iter().any(|u| u == *h))
        .count();
    if missing > 0 {
        if !text.is_empty() {
            text.push('\u{3000}');
        }
        text.push_str(&format_local(
            &texts.local("replay_share_row_hands_missing"),
            &[missing.to_string()],
        ));
    }
    text
}

/// The substitution context for `ReplaceTags`.
#[derive(Debug, Clone)]
pub struct ReplaceCtx<'a> {
    /// The pending ask is the rank-upload ask (vs the share ask).
    pub ask_is_rank: bool,
    /// The posted-announcement text (`postedText`), if any.
    pub posted_text: Option<&'a str>,
    /// `GetReplayStageName(shelf stage)` ("" without a stage).
    pub borrow_stage_name: String,
    /// `Need(shelf stage) - 1` (0 without a stage).
    pub borrow_need_minus_1: i32,
    /// `ShelfStageDisplayName(shelf stage)` ("" without one).
    pub share_stage_name: String,
    /// The five shelf rows (`ShelfEntry(1..=5)`).
    pub rows: [Option<&'a ShareEntry>; 5],
    pub save: &'a ShareSaveView<'a>,
}

/// `ReplaceTags(text)`: substitutes the share tags —
/// `[SHAREASKTITLE]`/`[SHAREASKBODY]`, `[RANKPOSTED]`,
/// `[SHAREFBTITLE]`/`[SHAREFBBODY]`,
/// `[BORROWTITLE]`/`[BORROWBODY]`, `[SHARESTAGE]`, and the
/// per-row `[SHAREn]` / `[SHAREnDESC]` (the helpful suffix is
/// added only while the description fits width 40; the
/// official suffix always fits).
pub fn replace_tags(text: &str, ctx: &ReplaceCtx, texts: &dyn ShareText) -> String {
    let mut text = text.to_string();
    if text.contains("[SHAREASK") {
        let (title_key, body_key) = if ctx.ask_is_rank {
            ("rank_upload_ask_title", "rank_upload_ask_body")
        } else {
            ("replay_share_ask_title", "replay_share_ask_body")
        };
        text = text.replace("[SHAREASKTITLE]", &texts.local(title_key));
        text = text.replace("[SHAREASKBODY]", &texts.local(body_key));
    }
    if text.contains("[RANKPOSTED]") {
        text = text.replace("[RANKPOSTED]", ctx.posted_text.unwrap_or(""));
    }
    if text.contains("[SHAREFB") {
        text = text.replace("[SHAREFBTITLE]", &texts.local("replay_share_fb_title"));
        text = text.replace("[SHAREFBBODY]", &texts.local("replay_share_fb_body"));
    }
    if text.contains("[BORROW") {
        let title = format_local(
            &texts.local("replay_borrow_confirm_title"),
            &[
                ctx.borrow_stage_name.clone(),
                ctx.borrow_need_minus_1.to_string(),
            ],
        );
        text = text.replace("[BORROWTITLE]", &title);
        text = text.replace("[BORROWBODY]", &texts.local("replay_borrow_confirm_body"));
    }
    if text.contains("[SHARESTAGE]") {
        text = text.replace("[SHARESTAGE]", &ctx.share_stage_name);
    }
    for i in 1..=5 {
        let tag = format!("[SHARE{i}");
        if !text.contains(&tag) {
            continue;
        }
        let entry = ctx.rows[i - 1];
        let (title, desc) = match entry {
            None => (String::new(), String::new()),
            Some(e) => {
                let title = share_row_title(e, texts);
                let mut desc = row_diff_text(e, ctx.save, texts);
                if e.official != 0 {
                    if !desc.is_empty() {
                        desc.push('\u{3000}');
                    }
                    desc.push_str(&texts.local("replay_share_row_official"));
                } else if e.helpful > 0 {
                    let mut suffix = String::new();
                    if !desc.is_empty() {
                        suffix.push('\u{3000}');
                    }
                    suffix.push_str(&format_local(
                        &texts.local("replay_share_row_helpful"),
                        &[e.helpful.to_string()],
                    ));
                    if display_width(&format!("{desc}{suffix}")) <= 40 {
                        desc.push_str(&suffix);
                    }
                }
                (title, desc)
            }
        };
        text = text.replace(&format!("{tag}DESC]"), &desc);
        text = text.replace(&format!("{tag}]"), &title);
    }
    text
}

// ---------------------------------------------------------------------
// ReplayShareBundle: staleness arithmetic.
// ---------------------------------------------------------------------

/// `AgeSec()`: seconds since the last successful bundle check,
/// −1 when never checked, capped at i32::MAX.
pub fn bundle_age_sec(last_check_unix: Option<i64>, now_unix: i64) -> i32 {
    match last_check_unix {
        None => -1,
        Some(last) => (now_unix - last).min(i64::from(i32::MAX)) as i32,
    }
}

/// `RefreshIfStale(reason)`'s decision: refetch when the save
/// exists, no fetch is running, the endpoint is the attempted
/// one, and the bundle is at least an hour old (or unchecked).
pub fn bundle_refresh_due(
    save_present: bool,
    fetching: bool,
    endpoint: &str,
    attempted_endpoint: &str,
    age_sec: i32,
) -> bool {
    save_present
        && !fetching
        && !endpoint.is_empty()
        && endpoint == attempted_endpoint
        && !(0..3600).contains(&age_sec)
}
