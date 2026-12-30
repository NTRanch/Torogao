//! The Campaign hosted-core adapter: maji-iki's hub campaign
//! ([`crate::campaign::Campaign`]) behind torogao-runtime's
//! [`GameCore`] contract (GT23 follow-on, 2026-12-29 — the
//! adoption Leg 1's record named as its residual: "`play_main`'s
//! Campaign driving was NOT re-pointed").
//!
//! The Campaign is the title-specific core; everything the
//! runtime owns — session discipline, the op log, the hash
//! chain, the save envelope, replay — wraps it through this
//! adapter, the same shape [`crate::host`] gave the replay
//! core. The adapter is deliberately thin:
//!
//! - one `step` is one tick; the tick counter lives here (the
//!   Campaign has no tick of its own) and is stamped into the
//!   save blob, so the runtime envelope's tick binding
//!   verifies;
//! - the campaign's verbs ride the vocabulary's open hatch,
//!   [`Command::Invoke`], in the campaign's own vocabulary:
//!   `begin_new_game`, `act [code]` (0 Story, 1 School,
//!   2 Field, 3 SexRoom, 4 Rest), `notify_script_finished`,
//!   `notify_sex_room_exited`, `notify_battle_finished
//!   [victory 0|1, hp]`. Malformed verbs (unknown name, wrong
//!   arity, bad code or flag) are Refused by name and change
//!   nothing. [`Command::Advance`] is an empty tick — and the
//!   shell's continue-path drain trigger. Vocabulary the
//!   campaign does not consume (pointer, key, pad, lifecycle,
//!   event, choice, interact, offer) is [`Verdict::Ignored`],
//!   per the contract;
//! - the event drain lives INSIDE `step`: popping a content
//!   event arms the campaign's completion slot, so the drain
//!   mutates sim state and may not be a shell-side read. After
//!   the commands apply, the adapter pops events until one
//!   needs completion (or the queue empties) and reports them
//!   as canonical event lines ([`event_line`] /
//!   [`parse_event_line`] are exact inverses) in the step
//!   report; the shell consumes the lines wholesale and
//!   presents the content;
//! - `state_hash` is SHA-256 over the canonical record section
//!   (below) of the campaign's persisted projection — the Pla
//!   record of [`Campaign::to_game_state`]. The projection is
//!   the identity: it is all the campaign's own on-disk format
//!   persists, and the adapter forks nothing;
//! - the save blob is the adapter's own record
//!   (`maji-campaign-save/1`): header, tick, the canonical
//!   record section, a `checksum=` line binding the section's
//!   hash, and the campaign's surface block
//!   ([`Campaign::surface_snapshot`]: the event queue, the
//!   armed completion slot, the pending activity, the started
//!   flag — the state the projection does not carry, which a
//!   hosted load must restore for the runtime's
//!   save/load-continuity rule; the title's own disk save
//!   drops that state, which is the disk format's business,
//!   not the hosted core's). `load` parses and verifies the
//!   whole blob, rebuilds a scratch campaign through
//!   [`Campaign::from_game_state`], restores the surface
//!   block onto it, checks the scratch projection's hash
//!   against the claimed checksum and the scratch surface
//!   against the blob's block, and only then swaps it in, so
//!   a failed load mutates nothing. The campaign carries no
//!   edition or seed of its own (it is Paid-only by
//!   construction), so the blob binds none.
//!
//! The canonical record grammar — one grammar for the state
//! hash, the blob, and the identity gate: for each (key, value)
//! of the Pla record in `BTreeMap` order, one line
//! `{key}={enc}` where `enc` is `i<n>;` for an int, `f<0|1>;`
//! for a flag, `t<hex of the UTF-8 bytes>;` for text, and
//! `l<count>;` followed by the items' encodings for a list.
//!
//! Kept as data-format compatibility artefacts, by name: the
//! on-disk save stack (`save`, `save0551`) — the shell keeps
//! persisting through [`Campaign::save`], so the title's save
//! files stay byte-compatible — and the `.detreplay.gz`
//! record/play format on the replay core's side.

use torogao_runtime::{
    Command, GameCore, Hash, MeterView, PresentationState, Refusal, RefusalClass, SaveBlob,
    StepReport, Verdict,
};

use crate::campaign::{Activity, BattleKind, Campaign, CampaignEvent};
use crate::data::Tables;
use crate::save::{Category, CategoryData, GameState, Record, Value};

/// The blob's header line: the adapter's own save format
/// stamp. A future format is a deliberate, gated act.
const SAVE_HEADER: &str = "maji-campaign-save/1";

/// The hosted core's stable identity.
const CORE_ID: &str = "maji-iki-campaign";

/// Maji_Iki's hub campaign, hosted on torogao-runtime.
pub struct CampaignCore {
    campaign: Campaign,
    tables: Tables,
    tick: u64,
}

impl CampaignCore {
    /// A fresh core: an unstarted campaign over `tables`,
    /// tick 0. Drive `begin_new_game` (or wrap a loaded
    /// campaign with [`CampaignCore::from_campaign`]) to start.
    pub fn new(tables: Tables) -> Self {
        let campaign = Campaign::new(&tables);
        CampaignCore {
            campaign,
            tables,
            tick: 0,
        }
    }

    /// Wraps an already-built campaign (the shell's continue
    /// path: a campaign loaded through the title's own save
    /// stack) at tick 0. The session built around the wrapper
    /// re-derives its genesis from the wrapped state, so the
    /// envelope the shell synthesises for the load verifies
    /// against this core exactly as a fresh save would.
    pub fn from_campaign(campaign: Campaign, tables: Tables) -> Self {
        CampaignCore {
            campaign,
            tables,
            tick: 0,
        }
    }

    /// The wrapped campaign (read-only: hosts inspect, they do
    /// not mutate outside `step`).
    pub fn campaign(&self) -> &Campaign {
        &self.campaign
    }

    fn invoke(&mut self, verb: &str, args: &[i64]) -> Verdict {
        fn arity(verb: &str, args: &[i64], want: usize) -> Option<Verdict> {
            (args.len() != want).then(|| Verdict::Refused {
                reason: format!("verb '{verb}' takes {want} arguments, got {}", args.len()),
            })
        }
        if let Some(refusal) = arity(verb, args, arity_of(verb)) {
            return refusal;
        }
        match verb {
            "begin_new_game" => {
                self.campaign.begin_new_game(&self.tables);
                Verdict::Applied
            }
            "act" => match activity_from_code(args[0]) {
                Some(activity) => {
                    self.campaign.act(activity);
                    Verdict::Applied
                }
                None => Verdict::Refused {
                    reason: format!("activity code {} does not exist", args[0]),
                },
            },
            "notify_script_finished" => {
                self.campaign.notify_script_finished();
                Verdict::Applied
            }
            "notify_sex_room_exited" => {
                self.campaign.notify_sex_room_exited();
                Verdict::Applied
            }
            "notify_battle_finished" => match args[0] {
                0 | 1 => {
                    self.campaign.notify_battle_finished(args[0] == 1, args[1]);
                    Verdict::Applied
                }
                other => Verdict::Refused {
                    reason: format!("victory flag {other} is not 0 or 1"),
                },
            },
            _ => Verdict::Refused {
                reason: format!("unknown verb '{verb}'"),
            },
        }
    }

    fn apply(&mut self, command: &Command) -> Verdict {
        match command {
            Command::Advance => Verdict::Applied,
            Command::Invoke { verb, args } => self.invoke(verb, args),
            Command::PointerTap { .. }
            | Command::PointerHold { .. }
            | Command::PointerDrag { .. }
            | Command::KeyPress { .. }
            | Command::PadPress { .. }
            | Command::PadAxis { .. }
            | Command::Pause
            | Command::Resume
            | Command::Suspend
            | Command::Event { .. }
            | Command::Choice { .. }
            | Command::Interact { .. }
            | Command::Offer { .. } => Verdict::Ignored {
                reason: "the maji campaign core consumes Invoke and Advance only".to_string(),
            },
        }
    }
}

/// The argument count of a verb, or `usize::MAX` for an
/// unknown verb (its arity check passes and the verb match
/// refuses it by name).
fn arity_of(verb: &str) -> usize {
    match verb {
        "begin_new_game" | "notify_script_finished" | "notify_sex_room_exited" => 0,
        "act" => 1,
        "notify_battle_finished" => 2,
        _ => usize::MAX,
    }
}

/// The `act` code of an activity (the verb grammar's table;
/// [`activity_from_code`] is its inverse).
fn activity_code(activity: Activity) -> i64 {
    match activity {
        Activity::Story => 0,
        Activity::School => 1,
        Activity::Field => 2,
        Activity::SexRoom => 3,
        Activity::Rest => 4,
    }
}

fn activity_from_code(code: i64) -> Option<Activity> {
    match code {
        0 => Some(Activity::Story),
        1 => Some(Activity::School),
        2 => Some(Activity::Field),
        3 => Some(Activity::SexRoom),
        4 => Some(Activity::Rest),
        _ => None,
    }
}

/// The Invoke command beginning a new game.
pub fn begin_new_game_command() -> Command {
    Command::Invoke {
        verb: "begin_new_game".to_string(),
        args: Vec::new(),
    }
}

/// The Invoke command choosing a hub activity.
pub fn act_command(activity: Activity) -> Command {
    Command::Invoke {
        verb: "act".to_string(),
        args: vec![activity_code(activity)],
    }
}

/// The Invoke command reporting a scene finished.
pub fn notify_script_finished_command() -> Command {
    Command::Invoke {
        verb: "notify_script_finished".to_string(),
        args: Vec::new(),
    }
}

/// The Invoke command reporting the sex room exited.
pub fn notify_sex_room_exited_command() -> Command {
    Command::Invoke {
        verb: "notify_sex_room_exited".to_string(),
        args: Vec::new(),
    }
}

/// The Invoke command reporting a battle finished.
pub fn notify_battle_finished_command(victory: bool, player_hp_after: i64) -> Command {
    Command::Invoke {
        verb: "notify_battle_finished".to_string(),
        args: vec![if victory { 1 } else { 0 }, player_hp_after],
    }
}

/// One campaign event's canonical line (the step report's
/// event grammar; [`parse_event_line`] is its exact inverse).
/// An id rides as the rest of the line, verbatim, so ids with
/// spaces or non-ASCII text round-trip.
pub fn event_line(event: &CampaignEvent) -> String {
    match event {
        CampaignEvent::PlayAdv { id } => format!("play_adv {id}"),
        CampaignEvent::PlaySadv { id } => format!("play_sadv {id}"),
        CampaignEvent::EnterSexRoom => "enter_sex_room".to_string(),
        CampaignEvent::EnterField { kind } => format!(
            "enter_field {}",
            match kind {
                BattleKind::Field => "field",
                BattleKind::NoiseDefeat => "noise_defeat",
                BattleKind::LastDungeon => "last_dungeon",
            }
        ),
        CampaignEvent::GoHome => "go_home".to_string(),
        CampaignEvent::DayEnded { day } => format!("day_ended {day}"),
        CampaignEvent::Dream {
            scene_num,
            event_id,
        } => format!("dream {scene_num} {event_id}"),
        CampaignEvent::Leaped { loop_counter } => format!("leaped {loop_counter}"),
        CampaignEvent::StoryExhausted => "story_exhausted".to_string(),
        CampaignEvent::CampaignCleared => "campaign_cleared".to_string(),
    }
}

/// Parses one canonical event line. `None` on any deviation:
/// the grammar is exact, so a line that deviates is not a line
/// this adapter wrote.
pub fn parse_event_line(line: &str) -> Option<CampaignEvent> {
    if let Some(id) = line.strip_prefix("play_adv ") {
        return Some(CampaignEvent::PlayAdv { id: id.to_string() });
    }
    if let Some(id) = line.strip_prefix("play_sadv ") {
        return Some(CampaignEvent::PlaySadv { id: id.to_string() });
    }
    if let Some(kind) = line.strip_prefix("enter_field ") {
        return Some(CampaignEvent::EnterField {
            kind: match kind {
                "field" => BattleKind::Field,
                "noise_defeat" => BattleKind::NoiseDefeat,
                "last_dungeon" => BattleKind::LastDungeon,
                _ => return None,
            },
        });
    }
    if let Some(day) = line.strip_prefix("day_ended ") {
        return Some(CampaignEvent::DayEnded {
            day: day.parse().ok()?,
        });
    }
    if let Some(rest) = line.strip_prefix("dream ") {
        let mut parts = rest.split(' ');
        let scene_num: u32 = parts.next()?.parse().ok()?;
        let event_id: u32 = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        return Some(CampaignEvent::Dream {
            scene_num,
            event_id,
        });
    }
    if let Some(n) = line.strip_prefix("leaped ") {
        return Some(CampaignEvent::Leaped {
            loop_counter: n.parse().ok()?,
        });
    }
    match line {
        "enter_sex_room" => Some(CampaignEvent::EnterSexRoom),
        "go_home" => Some(CampaignEvent::GoHome),
        "story_exhausted" => Some(CampaignEvent::StoryExhausted),
        "campaign_cleared" => Some(CampaignEvent::CampaignCleared),
        _ => None,
    }
}

// ---------------------------------------------------------------- record grammar

/// One value's canonical encoding (see the module doc).
fn encode_value(value: &Value, out: &mut String) {
    match value {
        Value::Int(n) => out.push_str(&format!("i{n};")),
        Value::Flag(b) => out.push_str(if *b { "f1;" } else { "f0;" }),
        Value::Text(s) => {
            out.push('t');
            for byte in s.as_bytes() {
                out.push_str(&format!("{byte:02x}"));
            }
            out.push(';');
        }
        Value::List(items) => {
            out.push_str(&format!("l{};", items.len()));
            for item in items {
                encode_value(item, out);
            }
        }
    }
}

/// Parses one value at `cursor` (the inverse of
/// [`encode_value`]); advances the cursor past it. `None` on
/// any deviation.
fn parse_value(bytes: &[u8], cursor: &mut usize) -> Option<Value> {
    let tag = *bytes.get(*cursor)?;
    *cursor += 1;
    let read_to_semi = |bytes: &[u8], cursor: &mut usize| -> Option<String> {
        let start = *cursor;
        while *cursor < bytes.len() && bytes[*cursor] != b';' {
            *cursor += 1;
        }
        if *cursor >= bytes.len() {
            return None;
        }
        let text = std::str::from_utf8(&bytes[start..*cursor])
            .ok()?
            .to_string();
        *cursor += 1; // the ';'
        Some(text)
    };
    match tag {
        b'i' => Some(Value::Int(read_to_semi(bytes, cursor)?.parse().ok()?)),
        b'f' => match read_to_semi(bytes, cursor)?.as_str() {
            "0" => Some(Value::Flag(false)),
            "1" => Some(Value::Flag(true)),
            _ => None,
        },
        b't' => {
            let hex = read_to_semi(bytes, cursor)?;
            if hex.len() % 2 != 0 {
                return None;
            }
            let mut raw = Vec::with_capacity(hex.len() / 2);
            let mut chars = hex.bytes();
            while let Some(hi) = chars.next() {
                let lo = chars.next()?;
                let pair = [hi, lo];
                raw.push(u8::from_str_radix(std::str::from_utf8(&pair).ok()?, 16).ok()?);
            }
            Some(Value::Text(String::from_utf8(raw).ok()?))
        }
        b'l' => {
            let count: usize = read_to_semi(bytes, cursor)?.parse().ok()?;
            let mut items = Vec::with_capacity(count);
            for _ in 0..count {
                items.push(parse_value(bytes, cursor)?);
            }
            Some(Value::List(items))
        }
        _ => None,
    }
}

/// The canonical record section of a campaign's persisted
/// projection (see the module doc): one `{key}={enc}` line per
/// Pla entry, in `BTreeMap` order.
fn record_section(campaign: &Campaign) -> String {
    let state = campaign.to_game_state();
    let empty = Record::new();
    let record = state.pla().unwrap_or(&empty);
    let mut out = String::new();
    for (key, value) in record {
        out.push_str(key);
        out.push('=');
        encode_value(value, &mut out);
        out.push('\n');
    }
    out
}

impl GameCore for CampaignCore {
    fn core_id(&self) -> &str {
        CORE_ID
    }

    fn tick(&self) -> u64 {
        self.tick
    }

    fn step(&mut self, commands: &[Command]) -> StepReport {
        let mut verdicts = Vec::with_capacity(commands.len());
        for command in commands {
            verdicts.push(self.apply(command));
        }
        self.tick += 1;
        // The event drain (see the module doc): pop until an
        // event arms the completion slot or the queue empties.
        let mut events = Vec::new();
        while !self.campaign.awaiting_completion() {
            match self.campaign.take_event() {
                Some(event) => events.push(event_line(&event)),
                None => break,
            }
        }
        StepReport {
            tick: self.tick,
            verdicts,
            events,
        }
    }

    fn state_hash(&self) -> Hash {
        Hash::sha256(record_section(&self.campaign).as_bytes())
    }

    fn save(&self) -> Result<SaveBlob, Refusal> {
        let section = record_section(&self.campaign);
        let checksum = Hash::sha256(section.as_bytes());
        Ok(SaveBlob(format!(
            "{SAVE_HEADER}\ntick={}\n{section}checksum={}\n{}",
            self.tick,
            checksum.0,
            self.campaign.surface_snapshot()
        )))
    }

    fn load(&mut self, blob: &SaveBlob) -> Result<(), Refusal> {
        let malformed = |message: String| Refusal::new(RefusalClass::Malformed, message);
        let mut lines = blob.as_str().lines();
        if lines.next() != Some(SAVE_HEADER) {
            return Err(malformed(format!(
                "blob does not open with '{SAVE_HEADER}'"
            )));
        }
        let tick_line = lines
            .next()
            .ok_or_else(|| malformed("blob has no tick line".to_string()))?;
        let tick: u64 = tick_line
            .strip_prefix("tick=")
            .ok_or_else(|| malformed("blob's second line is not its tick".to_string()))?
            .parse()
            .map_err(|_| malformed("blob tick is not a number".to_string()))?;
        let rest: Vec<&str> = lines.collect();
        // The checksum line divides the blob: the record
        // section above it, the surface block below it.
        let checksum_at = rest
            .iter()
            .position(|line| line.starts_with("checksum="))
            .ok_or_else(|| malformed("blob has no checksum line".to_string()))?;
        let (record_lines, after_checksum) = rest.split_at(checksum_at);
        let claimed = after_checksum[0]
            .strip_prefix("checksum=")
            .expect("position() found the checksum prefix");
        let surface = after_checksum[1..].join("\n");
        if !surface.starts_with("surface/1\n") || !surface.ends_with("\nend") {
            return Err(malformed(
                "blob's surface block is missing or truncated".to_string(),
            ));
        }
        let mut record = Record::new();
        for line in record_lines {
            let (key, enc) = line
                .split_once('=')
                .ok_or_else(|| malformed(format!("blob record line '{line}' has no '='")))?;
            let bytes = enc.as_bytes();
            let mut cursor = 0usize;
            let value = parse_value(bytes, &mut cursor)
                .ok_or_else(|| malformed(format!("blob record line '{line}' does not parse")))?;
            if cursor != bytes.len() {
                return Err(malformed(format!(
                    "blob record line '{line}' has trailing data"
                )));
            }
            if record.insert(key.to_string(), value).is_some() {
                return Err(malformed(format!("blob record carries key '{key}' twice")));
            }
        }
        // Rebuild a scratch campaign from the parsed record,
        // restore the blob's surface block onto it, and verify
        // both halves reproduce the blob before anything
        // mutates.
        let mut state = GameState::new();
        state
            .categories
            .insert(Category::Pla, CategoryData::Record(record));
        let mut scratch = Campaign::from_game_state(&state, &self.tables);
        scratch
            .restore_surface(&surface)
            .map_err(|message| malformed(format!("blob surface block: {message}")))?;
        if scratch.surface_snapshot() != surface {
            return Err(malformed(
                "blob surface block does not round-trip through a rebuild".to_string(),
            ));
        }
        let actual = Hash::sha256(record_section(&scratch).as_bytes());
        if actual.0 != claimed {
            return Err(Refusal::new(
                RefusalClass::ReplayDivergence,
                format!(
                    "blob record rebuilds to checksum {}, blob claims {claimed}",
                    actual.0
                ),
            ));
        }
        // Every check has passed; only now does the core change.
        self.campaign = scratch;
        self.tick = tick;
        Ok(())
    }

    fn present(&self) -> PresentationState {
        let machine = self.campaign.machine();
        let (story_played, story_total) = self.campaign.story_progress();
        let count = |value: usize| i64::try_from(value).unwrap_or(i64::MAX);
        PresentationState {
            tick: self.tick,
            headline: self.campaign.status_line(),
            detail: None,
            meters: vec![
                MeterView {
                    id: "loop".to_string(),
                    value: i64::from(machine.loop_counter),
                },
                MeterView {
                    id: "day".to_string(),
                    value: i64::from(machine.loop_day),
                },
                MeterView {
                    id: "slice".to_string(),
                    value: i64::from(machine.loop_time),
                },
                MeterView {
                    id: "player_hp".to_string(),
                    value: self.campaign.player_hp(),
                },
                MeterView {
                    id: "story_played".to_string(),
                    value: count(story_played),
                },
                MeterView {
                    id: "story_total".to_string(),
                    value: count(story_total),
                },
                MeterView {
                    id: "cleared".to_string(),
                    value: i64::from(self.campaign.is_cleared()),
                },
            ],
            gauges: Vec::new(),
        }
    }
}
