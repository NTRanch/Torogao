//! Pass-3 adaptation of the Maji_Iki 0.551 autoplay harness cores
//! (comprehension map: `MAJI-0551-COMPREHENSION-PASS3-20261227.md`).
//!
//! Scope: the pure, deterministic cores of the AutoPlay* dev-bot
//! types — per-hand statistics, the event-log line format and
//! buffer policy, the screenshot file-name rule, the product
//! drive state machine, the input-script line grammar, the anchor
//! state-dump value formatter, and the state-dump JSON emitter
//! helpers. Host-coupled shells (file IO, Unity scene objects,
//! `Application.Quit`, live game-state polling) stay with the
//! host; their per-item dispositions are in the crate ledger
//! (`docs/maji-0551-adaptation-ledger.md`, pass-3 section).

use std::collections::VecDeque;

// ---------------------------------------------------------------------
// AutoPlayHandStats: per-hand-kind counters over kinds 0..64.
// ---------------------------------------------------------------------

/// Per-hand-kind autoplay statistics (`AutoPlayHandStats`).
/// Counters only move while `enabled` is set; out-of-range kinds
/// are ignored.
#[derive(Debug, Clone)]
pub struct HandStats {
    /// The original's `Enabled` gate (set by the harness host).
    pub enabled: bool,
    dmg: [i32; 64],
    hits: [i32; 64],
    kills: [i32; 64],
    bullets_del: [i32; 64],
    black_cancel: [i32; 64],
    any: bool,
}

impl Default for HandStats {
    fn default() -> Self {
        Self::new()
    }
}

impl HandStats {
    pub fn new() -> Self {
        HandStats {
            enabled: false,
            dmg: [0; 64],
            hits: [0; 64],
            kills: [0; 64],
            bullets_del: [0; 64],
            black_cancel: [0; 64],
            any: false,
        }
    }

    fn in_range(&self, hand_kind: i32) -> bool {
        self.enabled && (0..64).contains(&hand_kind)
    }

    /// `AddDamage(handKind, dealt, killed)`: damage accumulates
    /// only when `dealt > 0`; the hit always counts; a kill counts
    /// separately.
    pub fn add_damage(&mut self, hand_kind: i32, dealt: i32, killed: bool) {
        if !self.in_range(hand_kind) {
            return;
        }
        let k = hand_kind as usize;
        if dealt > 0 {
            self.dmg[k] += dealt;
        }
        self.hits[k] += 1;
        if killed {
            self.kills[k] += 1;
        }
        self.any = true;
    }

    /// `AddBulletDeleted(handKind)`.
    pub fn add_bullet_deleted(&mut self, hand_kind: i32) {
        if !self.in_range(hand_kind) {
            return;
        }
        self.bullets_del[hand_kind as usize] += 1;
        self.any = true;
    }

    /// `AddCancelledByBlack(handKind)`.
    pub fn add_cancelled_by_black(&mut self, hand_kind: i32) {
        if !self.in_range(hand_kind) {
            return;
        }
        self.black_cancel[hand_kind as usize] += 1;
        self.any = true;
    }

    /// `AppendJson(sb)`: appends the `"hand_stats":[...],` fragment.
    /// A kind is emitted only when it has hits, deleted bullets, or
    /// black cancels — a kind with only damage or kills is omitted
    /// (faithful quirk of the original).
    pub fn append_json(&self, out: &mut String) {
        out.push_str("\"hand_stats\":[");
        if self.any {
            let mut emitted = 0;
            for i in 0..64 {
                if self.hits[i] != 0 || self.bullets_del[i] != 0 || self.black_cancel[i] != 0 {
                    if emitted > 0 {
                        out.push(',');
                    }
                    out.push_str(&format!(
                        "{{\"kind\":{},\"dmg\":{},\"hits\":{},\"kills\":{},\"bullets_del\":{},\"black_cancel\":{}}}",
                        i, self.dmg[i], self.hits[i], self.kills[i], self.bullets_del[i],
                        self.black_cancel[i]
                    ));
                    emitted += 1;
                }
            }
        }
        out.push_str("],");
    }
}

// ---------------------------------------------------------------------
// AutoPlayEventLog: line format + buffer/flush policy.
// ---------------------------------------------------------------------

/// The buffered core of `AutoPlayEventLog`. The host owns the log
/// file: when [`EventLogCore::flush_due`] reports buffered text,
/// the host appends [`EventLogCore::buffered`] to the file and
/// calls [`EventLogCore::mark_flushed`] on success (on failure the
/// buffer is kept, mirroring the original's IOException swallow).
#[derive(Debug, Clone)]
pub struct EventLogCore {
    buffer: String,
    last_flush_time: f32,
    /// `LastEventName` of the most recent append.
    pub last_event_name: String,
    /// `LastEventFrame` of the most recent append.
    pub last_event_frame: i32,
}

impl Default for EventLogCore {
    fn default() -> Self {
        Self::new()
    }
}

impl EventLogCore {
    pub fn new() -> Self {
        EventLogCore {
            buffer: String::new(),
            last_flush_time: 0.0,
            last_event_name: String::new(),
            last_event_frame: 0,
        }
    }

    /// `AppendInternal(eventName, kvs)`: appends
    /// `[frame] NAME k=v k=v\n` — the frame is the logic frame in
    /// deterministic mode, else the render frame; key/value pairs
    /// step by two (a trailing odd element is dropped). Returns
    /// true when the append crossed the >1 s flush threshold.
    pub fn append(
        &mut self,
        event_name: &str,
        kvs: &[&str],
        deterministic_mode: bool,
        logic_frame: i32,
        frame_count: i32,
        unscaled_time: f32,
    ) -> bool {
        let frame = if deterministic_mode {
            logic_frame
        } else {
            frame_count
        };
        self.buffer.push_str(&format!("[{frame}] {event_name}"));
        let mut i = 0;
        while i + 1 < kvs.len() {
            self.buffer.push_str(&format!(" {}={}", kvs[i], kvs[i + 1]));
            i += 2;
        }
        self.buffer.push('\n');
        self.last_event_name = event_name.to_string();
        self.last_event_frame = frame;
        unscaled_time - self.last_flush_time > 1.0
    }

    /// `LoopTick()`: a flush is due when the buffer is non-empty
    /// and more than 1 s of unscaled time passed since the last
    /// flush.
    pub fn flush_due(&self, unscaled_time: f32) -> bool {
        !self.buffer.is_empty() && unscaled_time - self.last_flush_time > 1.0
    }

    /// The buffered text awaiting write.
    pub fn buffered(&self) -> &str {
        &self.buffer
    }

    /// `Flush()` success path: clears the buffer and stamps the
    /// flush time.
    pub fn mark_flushed(&mut self, unscaled_time: f32) {
        self.buffer.clear();
        self.last_flush_time = unscaled_time;
    }

    /// `OnQuit()`: appends the `AUTOPLAY_QUIT` event; the host
    /// then flushes unconditionally.
    pub fn on_quit(
        &mut self,
        deterministic_mode: bool,
        logic_frame: i32,
        frame_count: i32,
        unscaled_time: f32,
    ) {
        self.append(
            "AUTOPLAY_QUIT",
            &[],
            deterministic_mode,
            logic_frame,
            frame_count,
            unscaled_time,
        );
    }
}

// ---------------------------------------------------------------------
// AutoPlayScreenshot: language code + file-name rule.
// ---------------------------------------------------------------------

/// The `Cal.Language` values the screenshot rule reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Japanese,
    English,
    Chinese,
}

/// `LangCode()`: `"ja"` when no Cal instance exists; otherwise
/// English → `"en"`, Chinese → `"zh"`, anything else → `"ja"`.
pub fn lang_code(language: Option<Language>) -> &'static str {
    match language {
        None => "ja",
        Some(Language::English) => "en",
        Some(Language::Chinese) => "zh",
        Some(Language::Japanese) => "ja",
    }
}

/// `Sanitize(s)`: replaces every character outside
/// `[A-Za-z0-9_-]`, hiragana/katakana (U+3040–U+30FF), and CJK
/// ideographs (U+4E00–U+9FFF) with `'_'`.
pub fn sanitize_screenshot_part(s: &str) -> String {
    s.chars()
        .map(|c| {
            let ok = c.is_ascii_alphanumeric()
                || c == '_'
                || c == '-'
                || ('\u{3040}'..='\u{30ff}').contains(&c)
                || ('\u{4e00}'..='\u{9fff}').contains(&c);
            if ok { c } else { '_' }
        })
        .collect()
}

/// The file name `Capture(tag)` queues:
/// `{lang}_{sanitized target}_{seq:04}[_{sanitized tag}].png`,
/// with the target falling back to `"noid"` when unset.
pub fn screenshot_file_name(
    language: Option<Language>,
    menu_target_id: Option<&str>,
    seq: i32,
    tag: &str,
) -> String {
    let target = match menu_target_id {
        Some(t) if !t.is_empty() => t,
        _ => "noid",
    };
    let tag_part = if tag.is_empty() {
        String::new()
    } else {
        format!("_{}", sanitize_screenshot_part(tag))
    };
    format!(
        "{}_{}_{:04}{}.png",
        lang_code(language),
        sanitize_screenshot_part(target),
        seq,
        tag_part
    )
}

// ---------------------------------------------------------------------
// AutoPlayProduct: the product drive state machine (value core).
// ---------------------------------------------------------------------

/// The persisted product-drive fields (`Save._autoplay_drive` and
/// the three segment settings).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DriveState {
    /// `""`, `"auto"`, or `"handoff"`.
    pub drive: String,
    pub seg_menu: i32,
    pub seg_zako: i32,
    pub seg_boss: i32,
}

/// An event-log line a drive transition emits, as
/// `(name, key/value pairs)` for the host's event log.
pub type DriveEvent = (&'static str, Vec<(&'static str, String)>);

/// `IsSettingsAvailable()`: the settings surface exists only on
/// dev builds.
pub fn product_settings_available(is_dev_build: bool) -> bool {
    is_dev_build
}

/// `IsDriving()`.
pub fn product_is_driving(state: &DriveState) -> bool {
    state.drive == "auto"
}

/// `IsHandingOff()`.
pub fn product_is_handing_off(state: &DriveState) -> bool {
    state.drive == "handoff"
}

/// `GetSegment()`: `"menu"` unless an exploration battle menu is
/// up, then `"zako"` while the boss counter is zero, else
/// `"boss"`.
pub fn product_segment(
    save_present: bool,
    in_exploration_battle_menu: bool,
    boss_counter: i32,
) -> &'static str {
    if !save_present || !in_exploration_battle_menu {
        return "menu";
    }
    if boss_counter == 0 { "zako" } else { "boss" }
}

/// `GetSegmentSetting(segment)`: menu and boss read their own
/// fields; every other segment name reads the zako field.
pub fn product_segment_setting(state: &DriveState, segment: &str) -> i32 {
    match segment {
        "menu" => state.seg_menu,
        "boss" => state.seg_boss,
        _ => state.seg_zako,
    }
}

fn set_segment_setting(state: &mut DriveState, segment: &str, value: i32) {
    match segment {
        "menu" => state.seg_menu = value,
        "boss" => state.seg_boss = value,
        _ => state.seg_zako = value,
    }
}

/// `CycleSegmentSetting(segment)`: menu toggles 0/1; boss and
/// zako cycle mod 3. The host persists the save afterwards
/// (the original sets `SavePlaOk`) and logs the returned event.
pub fn product_cycle_segment_setting(state: &mut DriveState, segment: &str) -> Option<DriveEvent> {
    let next = if segment == "menu" {
        if state.seg_menu == 0 { 1 } else { 0 }
    } else {
        (product_segment_setting(state, segment) + 1) % 3
    };
    set_segment_setting(state, segment, next);
    Some((
        "AUTOPLAY_SEG_SET",
        vec![("seg", segment.to_string()), ("v", next.to_string())],
    ))
}

/// `GetPolicy()`: `"watch"` only while driving and the current
/// segment's setting is 2; `"advance"` otherwise.
pub fn product_policy(state: &DriveState, segment: &str) -> &'static str {
    if product_is_driving(state) && product_segment_setting(state, segment) == 2 {
        "watch"
    } else {
        "advance"
    }
}

/// `OnFloorStart()`: without the settings surface the drive is
/// cleared; otherwise a non-zero segment setting drives `"auto"`,
/// and a zero setting turns an active drive into `"handoff"`.
pub fn product_on_floor_start(
    state: &mut DriveState,
    settings_available: bool,
    segment: &str,
) -> DriveEvent {
    if !settings_available {
        state.drive.clear();
    } else {
        let was_auto = state.drive == "auto";
        if product_segment_setting(state, segment) != 0 {
            state.drive = "auto".to_string();
        } else {
            state.drive = if was_auto {
                "handoff".to_string()
            } else {
                String::new()
            };
        }
    }
    (
        "AUTOPLAY_FLOOR",
        vec![("seg", segment.to_string()), ("drive", state.drive.clone())],
    )
}

/// `OnPauseMenuClosed()`: without the settings surface the drive
/// is cleared; otherwise the drive follows the current segment
/// setting, applied (and logged) only on change.
pub fn product_on_pause_menu_closed(
    state: &mut DriveState,
    settings_available: bool,
    segment: &str,
) -> Option<DriveEvent> {
    if !settings_available {
        state.drive.clear();
        return None;
    }
    let target = if product_segment_setting(state, segment) != 0 {
        "auto"
    } else {
        ""
    };
    if state.drive != target {
        state.drive = target.to_string();
        return Some(("AUTOPLAY_DRIVE", vec![("drive", target.to_string())]));
    }
    None
}

/// `OnExplorationEnd()`: clears the drive.
pub fn product_on_exploration_end(state: &mut DriveState) {
    state.drive.clear();
}

/// `OnHandoffAccepted()`: clears the drive and logs completion.
pub fn product_on_handoff_accepted(state: &mut DriveState) -> DriveEvent {
    state.drive.clear();
    ("AUTOPLAY_HANDOFF_DONE", Vec::new())
}

/// `IsAnySegmentAuto()`.
pub fn product_is_any_segment_auto(state: &DriveState) -> bool {
    if state.seg_menu == 0 && state.seg_zako == 0 {
        state.seg_boss != 0
    } else {
        true
    }
}

// ---------------------------------------------------------------------
// AutoPlayInput: the input-script line grammar (`ParseLine` +
// `MakeBasic`) as a pure parser. The consume loop that feeds
// frames to the game (anchor waits, WAIT countdowns, queue
// draining against live state) stays with the host; this parser
// owns the per-line expansion into a frame, queued follow-up
// frames, and side-effect directives for the host to perform.
// ---------------------------------------------------------------------

/// One scripted input frame (the original's `AutoPlayInput.Frame`
/// value surface).
#[derive(Debug, Clone, PartialEq)]
pub struct ScriptFrame {
    pub override_vector: bool,
    pub vector: (f32, f32),
    pub press_done: bool,
    pub press_cancel: bool,
    pub press_sub1: bool,
    pub press_sub2: bool,
    pub press_sp1: bool,
    pub press_l: bool,
    pub walker_driven: bool,
    pub from_record: bool,
    pub mouse_ops: Vec<String>,
}

impl Default for ScriptFrame {
    /// The C# default frame: no vector override, zero vector, no
    /// presses (the malformed `HOLD`/`LEVER` result).
    fn default() -> Self {
        ScriptFrame {
            override_vector: false,
            vector: (0.0, 0.0),
            press_done: false,
            press_cancel: false,
            press_sub1: false,
            press_sub2: false,
            press_sp1: false,
            press_l: false,
            walker_driven: false,
            from_record: false,
            mouse_ops: Vec::new(),
        }
    }
}

impl ScriptFrame {
    /// The zero-override frame most directives return.
    pub fn zero() -> Self {
        ScriptFrame {
            override_vector: true,
            ..ScriptFrame::default()
        }
    }
}

/// A side effect a script line asks the host to perform.
#[derive(Debug, Clone, PartialEq)]
pub enum ScriptEffect {
    /// `RESET_LATCHED`: reset the user's latched cursor.
    ResetLatchedCursor,
    /// `DET_MODAL_HOLD n`: set the debug modal-hold frame count
    /// (host also logs the event with its `frames` pair).
    DetModalHold(i32),
    /// `DET_ALIGN`: reset the logic accumulators (host logs it).
    DetAlign,
    /// `REPLAY_START_STATE <payload>`: hand the payload text to
    /// the start-state applier.
    ReplayStartState(String),
    /// `PTR_ ...`: hand the whole line to the pointer-input
    /// directive applier.
    PointerDirective(String),
    /// `WAIT_RUN`: arm the battle/run anchor wait.
    WaitRun,
    /// `WAIT_BATTLE`: arm the battle anchor wait.
    WaitBattle,
    /// `SET_LANG <code>`: switch language when `valid` (the code
    /// was `ja`/`en`/`zh` after lower-casing); otherwise the host
    /// logs the ignore warning.
    SetLanguage { code: String, valid: bool },
    /// Queue a screenshot with this tag (`""` = untagged).
    CaptureScreenshot(String),
    /// `HIDE_LAYERS <mask>`: host logs the camera description,
    /// applies the layer hide, and logs the mask.
    HideLayers(i32),
    /// `DEBUG_TELEGRAPH`: start a debug telegraph at the player.
    DebugTelegraph { radius: i32, delay: i32 },
    /// `END`: quit the application.
    RequestQuit,
    /// `BANDICAM_START` (host also logs the event).
    BandicamStart,
    /// `BANDICAM_STOP` (host also logs the event).
    BandicamStop,
    /// An event-log line whose name already embeds its argument
    /// (e.g. `SET_LANG en`, `SCREENSHOT boss`).
    LogEvent(String),
    /// A token `MakeBasic` did not recognise (host logs the
    /// `[AutoPlay] unknown token` warning).
    UnknownToken(String),
}

/// The result of parsing one script line.
#[derive(Debug, Clone, PartialEq)]
pub struct LineOutcome {
    pub frame: ScriptFrame,
    pub effects: Vec<ScriptEffect>,
}

/// Stateful script-line parser: holds the WAIT countdown and the
/// expanded-frame queue the original keeps on `AutoPlayInput`.
#[derive(Debug, Clone, Default)]
pub struct ScriptParser {
    /// Frames remaining after a `WAIT n` line (the original's
    /// `waitFramesRemaining`, set to n−1 by the WAIT line itself).
    pub wait_frames_remaining: i32,
    queue: VecDeque<ScriptFrame>,
}

impl ScriptParser {
    pub fn new() -> Self {
        ScriptParser::default()
    }

    /// The next queued expansion frame, if any.
    pub fn pop_queued(&mut self) -> Option<ScriptFrame> {
        self.queue.pop_front()
    }

    /// Queued expansion frames waiting.
    pub fn queued_len(&self) -> usize {
        self.queue.len()
    }

    fn basic(&mut self, token: &str, pressed: bool) -> LineOutcome {
        let mut frame = ScriptFrame::zero();
        let mut effects = Vec::new();
        match token.to_uppercase().as_str() {
            "U" => frame.vector = (0.0, 1.0),
            "D" => frame.vector = (0.0, -1.0),
            "L" => frame.vector = (-1.0, 0.0),
            "R" => frame.vector = (1.0, 0.0),
            "UR" => frame.vector = (0.707, 0.707),
            "UL" => frame.vector = (-0.707, 0.707),
            "DR" => frame.vector = (0.707, -0.707),
            "DL" => frame.vector = (-0.707, -0.707),
            "NEUTRAL" => frame.vector = (0.0, 0.0),
            "DONE" => frame.press_done = pressed,
            "CANCEL" => frame.press_cancel = pressed,
            "SUB1" => frame.press_sub1 = pressed,
            "SUB2" => frame.press_sub2 = pressed,
            "SP1" => frame.press_sp1 = pressed,
            "LANG" => frame.press_l = pressed,
            "END" => effects.push(ScriptEffect::RequestQuit),
            "BANDICAM_START" => {
                effects.push(ScriptEffect::BandicamStart);
                effects.push(ScriptEffect::LogEvent("BANDICAM_START".to_string()));
            }
            "BANDICAM_STOP" => {
                effects.push(ScriptEffect::BandicamStop);
                effects.push(ScriptEffect::LogEvent("BANDICAM_STOP".to_string()));
            }
            "SCREENSHOT" => {
                effects.push(ScriptEffect::CaptureScreenshot(String::new()));
                effects.push(ScriptEffect::LogEvent("SCREENSHOT".to_string()));
            }
            _ => effects.push(ScriptEffect::UnknownToken(token.to_string())),
        }
        LineOutcome { frame, effects }
    }

    /// `ParseLine(line)`: one script line to its frame, queued
    /// expansions, and effects, in the original's check order.
    pub fn parse_line(&mut self, line: &str) -> LineOutcome {
        let zero = || LineOutcome {
            frame: ScriptFrame::zero(),
            effects: Vec::new(),
        };
        if let Some(rest) = line.strip_prefix("WAIT ") {
            if let Ok(n) = rest.trim().parse::<i32>() {
                if n > 0 {
                    self.wait_frames_remaining = n - 1;
                }
            }
            return zero();
        }
        if let Some(token) = line.strip_prefix("TAP_") {
            let outcome = self.basic(token, true);
            self.queue.push_back(ScriptFrame::zero());
            return outcome;
        }
        if line == "RESET_LATCHED" {
            return LineOutcome {
                frame: ScriptFrame::zero(),
                effects: vec![ScriptEffect::ResetLatchedCursor],
            };
        }
        if let Some(rest) = line.strip_prefix("DET_MODAL_HOLD") {
            let mut outcome = zero();
            if let Ok(n) = rest.trim().parse::<i32>() {
                if n > 0 {
                    outcome.effects.push(ScriptEffect::DetModalHold(n));
                }
            }
            return outcome;
        }
        if line == "DET_ALIGN" {
            return LineOutcome {
                frame: ScriptFrame::zero(),
                effects: vec![ScriptEffect::DetAlign],
            };
        }
        if let Some(payload) = line.strip_prefix("REPLAY_START_STATE ") {
            return LineOutcome {
                frame: ScriptFrame::zero(),
                effects: vec![ScriptEffect::ReplayStartState(payload.to_string())],
            };
        }
        if line == "WAIT_RUN" {
            return LineOutcome {
                frame: ScriptFrame::zero(),
                effects: vec![ScriptEffect::WaitRun],
            };
        }
        if line.starts_with("PTR_") {
            return LineOutcome {
                frame: ScriptFrame::zero(),
                effects: vec![ScriptEffect::PointerDirective(line.to_string())],
            };
        }
        if let Some(rest) = line.strip_prefix("MOUSE_OP ") {
            let mut frame = ScriptFrame::zero();
            frame.mouse_ops.push(rest.trim().to_string());
            return LineOutcome {
                frame,
                effects: Vec::new(),
            };
        }
        if line == "WAIT_BATTLE" {
            return LineOutcome {
                frame: ScriptFrame::zero(),
                effects: vec![ScriptEffect::WaitBattle],
            };
        }
        if line.starts_with("F ") {
            let parts: Vec<&str> = line.split(' ').collect();
            if parts.len() >= 4 {
                if let (Ok(x), Ok(y), Ok(mask)) = (
                    parts[1].parse::<f32>(),
                    parts[2].parse::<f32>(),
                    parts[3].parse::<i32>(),
                ) {
                    let mut count: i32 = 1;
                    if parts.len() >= 5 {
                        count = parts[4].parse::<i32>().unwrap_or(0);
                    }
                    let frame = ScriptFrame {
                        override_vector: true,
                        vector: (x, y),
                        press_done: mask & 1 != 0,
                        press_cancel: mask & 2 != 0,
                        press_sub1: mask & 4 != 0,
                        press_sub2: mask & 8 != 0,
                        press_sp1: mask & 0x10 != 0,
                        press_l: mask & 0x20 != 0,
                        walker_driven: mask & 0x40 != 0,
                        from_record: true,
                        mouse_ops: Vec::new(),
                    };
                    for _ in 1..count {
                        self.queue.push_back(frame.clone());
                    }
                    return LineOutcome {
                        frame,
                        effects: Vec::new(),
                    };
                }
            }
            return zero();
        }
        if let Some(rest) = line.strip_prefix("SET_LANG ") {
            let code = rest.trim().to_lowercase();
            let valid = matches!(code.as_str(), "ja" | "en" | "zh");
            let mut effects = vec![ScriptEffect::SetLanguage {
                code: code.clone(),
                valid,
            }];
            if valid {
                effects.push(ScriptEffect::LogEvent(format!("SET_LANG {code}")));
            }
            return LineOutcome {
                frame: ScriptFrame::zero(),
                effects,
            };
        }
        if let Some(rest) = line.strip_prefix("SCREENSHOT ") {
            let tag = rest.trim().to_string();
            return LineOutcome {
                frame: ScriptFrame::zero(),
                effects: vec![
                    ScriptEffect::CaptureScreenshot(tag.clone()),
                    ScriptEffect::LogEvent(format!("SCREENSHOT {tag}")),
                ],
            };
        }
        if line.starts_with("HIDE_LAYERS") {
            let parts: Vec<&str> = line.split(' ').collect();
            let mask = if parts.len() >= 2 {
                parts[1].parse::<i32>().unwrap_or(0)
            } else {
                0
            };
            return LineOutcome {
                frame: ScriptFrame::zero(),
                effects: vec![ScriptEffect::HideLayers(mask)],
            };
        }
        if line.starts_with("DEBUG_TELEGRAPH") {
            let parts: Vec<&str> = line.split(' ').collect();
            let radius = if parts.len() >= 2 {
                parts[1].parse::<i32>().unwrap_or(0)
            } else {
                48
            };
            let delay = if parts.len() >= 3 {
                parts[2].parse::<i32>().unwrap_or(0)
            } else {
                120
            };
            return LineOutcome {
                frame: ScriptFrame::zero(),
                effects: vec![ScriptEffect::DebugTelegraph { radius, delay }],
            };
        }
        if line.starts_with("HOLD ") {
            let parts: Vec<&str> = line.split(' ').collect();
            if parts.len() >= 3 {
                let n = parts[2].parse::<i32>().unwrap_or(0);
                let outcome = self.basic(parts[1], true);
                for _ in 0..n - 1 {
                    self.queue.push_back(outcome.frame.clone());
                }
                return outcome;
            }
            return LineOutcome {
                frame: ScriptFrame::default(),
                effects: Vec::new(),
            };
        }
        if line.starts_with("LEVER ") {
            let parts: Vec<&str> = line.split(' ').collect();
            if parts.len() >= 3 {
                let n = parts[2].parse::<i32>().unwrap_or(0);
                let outcome = self.basic(parts[1], true);
                for k in 0..n {
                    if k > 0 {
                        self.queue.push_back(outcome.frame.clone());
                    }
                    self.queue.push_back(ScriptFrame::zero());
                }
                return outcome;
            }
            return LineOutcome {
                frame: ScriptFrame::default(),
                effects: Vec::new(),
            };
        }
        self.basic(line, true)
    }
}

/// `ReadNextLine`'s skip rule: empty lines, `#` comments, and
/// `R `/`K ` record lines never reach the parser.
pub fn is_skipped_script_line(line: &str) -> bool {
    line.is_empty() || line.starts_with('#') || line.starts_with("R ") || line.starts_with("K ")
}

/// The `#replay_ver=` header a script may carry (checked before
/// the `#` skip): returns the version text after the `=`.
pub fn replay_ver_directive(line: &str) -> Option<&str> {
    line.strip_prefix("#replay_ver=")
}

// ---------------------------------------------------------------------
// AnchorStateDump: the deterministic value formatter (`Fnv`,
// `Format`, `FormatItem`) over a host-supplied value tree. This
// closes the boundary the pass-2 format leg left open: RunTrace
// scalar rendering was `AnchorStateDump.Format`, a different type
// from the trace emitter — hosts now render through this port.
// ---------------------------------------------------------------------

/// A value in the anchor-dump tree, as the host's state walk
/// supplies it.
#[derive(Debug, Clone, PartialEq)]
pub enum AnchorValue {
    Null,
    Str(String),
    Bool(bool),
    /// Any C# primitive rendered by `Convert.ToString` invariant.
    Int(i64),
    Float32(f32),
    Float64(f64),
    /// An enum value, rendered by name.
    Enum(String),
    /// A primitive or value type pre-rendered by the host with
    /// `Convert.ToString` invariant semantics.
    Other(String),
    Seq(Vec<AnchorValue>),
    Dict(Vec<(AnchorValue, AnchorValue)>),
    /// A reference type: `Format` renders `obj:<name>` (the C#
    /// type's short `Name`).
    Object(String),
    /// A `UnityEngine.Object`: `FormatItem` renders `"uobj"`;
    /// `Format` renders `obj:<type name>`.
    UnityObject(String),
}

const FNV_SEED: u32 = 2_166_136_261;
const FNV_PRIME: u32 = 16_777_619;

/// `Fnv(s, h)`: FNV-1a over the string's UTF-16 code units, with
/// the original's extra final mix (`h ^= 0x1F; h *= prime`) once
/// per call.
pub fn anchor_fnv(s: &str, seed: u32) -> u32 {
    let mut h = seed;
    for unit in s.encode_utf16() {
        h ^= u32::from(unit);
        h = h.wrapping_mul(FNV_PRIME);
    }
    h ^= 0x1F;
    h = h.wrapping_mul(FNV_PRIME);
    h
}

fn format_r_f32(v: f32) -> String {
    // Rust's Display for floats is shortest round-trip, matching
    // the contract of .NET's "R" for the values the dumper emits.
    format!("{v}")
}

fn format_r_f64(v: f64) -> String {
    format!("{v}")
}

/// .NET "G" for a double (the `Convert.ToString` rendering):
/// shortest round-trip decimal, switching to scientific outside
/// the fixed-point range.
fn format_g_f64(v: f64) -> String {
    if v == 0.0 || (v.abs() >= 1e-4 && v.abs() < 1e15) {
        return format!("{v}");
    }
    let sci = format!("{:e}", v);
    let (mantissa, exp) = sci.split_once('e').expect("scientific form has e");
    let exp: i32 = exp.parse().expect("exponent parses");
    format!("{mantissa}E{exp:+03}")
}

/// `Format(v)`: the top-level deterministic rendering.
pub fn anchor_format(v: &AnchorValue) -> String {
    match v {
        AnchorValue::Null => "null".to_string(),
        AnchorValue::Str(text) => {
            let len = text.encode_utf16().count();
            if len > 120 {
                format!("str[{len}]#{:08x}", anchor_fnv(text, FNV_SEED))
            } else {
                text.replace('\n', "\\n")
            }
        }
        AnchorValue::Float32(f) => format_r_f32(*f),
        AnchorValue::Float64(f) => format_r_f64(*f),
        AnchorValue::Bool(b) => {
            if *b {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
        AnchorValue::Enum(name) => name.clone(),
        AnchorValue::Int(n) => n.to_string(),
        AnchorValue::Other(text) => text.clone(),
        AnchorValue::Dict(entries) => {
            let mut items: Vec<String> = entries
                .iter()
                .map(|(k, val)| format!("{}={}", anchor_format_item(k), anchor_format_item(val)))
                .collect();
            items.sort();
            let mut h = FNV_SEED;
            for item in &items {
                h = anchor_fnv(item, h);
            }
            format!("dict[{}]#{h:08x}", entries.len())
        }
        AnchorValue::Seq(items) => {
            let mut h = FNV_SEED;
            let mut count: usize = 0;
            for item in items {
                h = anchor_fnv(&anchor_format_item(item), h);
                count += 1;
                if count > 200_000 {
                    break;
                }
            }
            format!("seq[{count}]#{h:08x}")
        }
        AnchorValue::Object(name) => format!("obj:{name}"),
        AnchorValue::UnityObject(name) => format!("obj:{name}"),
    }
}

/// `FormatItem(item)`: the nested rendering used inside dict and
/// seq fingerprints. Only floats (single precision) and Unity
/// objects are special-cased; everything else goes through
/// `Convert.ToString` invariant semantics — booleans render
/// `True`/`False` here, unlike the top-level form.
pub fn anchor_format_item(v: &AnchorValue) -> String {
    match v {
        AnchorValue::Null => "null".to_string(),
        AnchorValue::Float32(f) => format_r_f32(*f),
        AnchorValue::UnityObject(_) => "uobj".to_string(),
        AnchorValue::Str(text) => text.clone(),
        AnchorValue::Bool(b) => {
            if *b {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        AnchorValue::Int(n) => n.to_string(),
        AnchorValue::Float64(f) => format_g_f64(*f),
        AnchorValue::Enum(name) => name.clone(),
        AnchorValue::Other(text) => text.clone(),
        // Convert.ToString on a collection yields its full .NET
        // type name; these are the shapes the state walk boxes.
        AnchorValue::Seq(_) => "System.Collections.Generic.List`1[System.Object]".to_string(),
        AnchorValue::Dict(_) => {
            "System.Collections.Generic.Dictionary`2[System.Object,System.Object]".to_string()
        }
        AnchorValue::Object(name) => name.clone(),
    }
}

// ---------------------------------------------------------------------
// StateDumper: the state.json emitter helpers (`EscapeJson`, the
// Append*Field family, `AppendBulletNear`, `AppendMenuItem`,
// `MakeKeys`, and the menu-item getters). The snapshot assembly
// itself polls live game state and stays with the host; the
// schema is documented in the comprehension entry for
// `StateDumper.WriteState`.
// ---------------------------------------------------------------------

/// `EscapeJson(s)`: backslash and quote are escaped, `\n` becomes
/// `\\n`, and `\r` is removed outright. Nothing else is escaped
/// (faithful quirk: no `\t` or control-character handling).
pub fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            _ => out.push(c),
        }
    }
    out
}

fn comma(out: &mut String, last: bool) {
    if !last {
        out.push(',');
    }
}

/// `AppendField(key, string val, last)`: quoted, escaped.
pub fn append_field_str(out: &mut String, key: &str, val: &str, last: bool) {
    out.push_str(&format!("\"{key}\":\"{}\"", escape_json(val)));
    comma(out, last);
}

/// `AppendField(key, int val, last)`: bare integer.
pub fn append_field_int(out: &mut String, key: &str, val: i32, last: bool) {
    out.push_str(&format!("\"{key}\":{val}"));
    comma(out, last);
}

/// `AppendIntField(key, val, last)`: identical to the int
/// `AppendField` overload in the original (both exist).
pub fn append_int_field(out: &mut String, key: &str, val: i32, last: bool) {
    append_field_int(out, key, val, last);
}

/// `AppendFloatField(key, val, last)`: `"F2"` invariant — always
/// two decimal places.
pub fn append_float_field(out: &mut String, key: &str, val: f32, last: bool) {
    out.push_str(&format!("\"{key}\":{val:.2}"));
    comma(out, last);
}

/// `AppendBoolField(key, val, last)`.
pub fn append_bool_field(out: &mut String, key: &str, val: bool, last: bool) {
    out.push_str(&format!("\"{key}\":{}", if val { "true" } else { "false" }));
    comma(out, last);
}

/// `AppendStrField(key, val, last)`: quoted but **not** escaped;
/// null renders as the empty string (faithful quirk — menu text
/// with a quote in it produces invalid JSON, as in the original).
pub fn append_str_field(out: &mut String, key: &str, val: Option<&str>, last: bool) {
    out.push_str(&format!("\"{key}\":\"{}\"", val.unwrap_or("")));
    comma(out, last);
}

/// `AppendBulletNear(px, py, dist)`: one nearest-bullet object
/// with integer positions and an `"F1"` distance.
pub fn append_bullet_near(out: &mut String, px: i32, py: i32, dist: f32) {
    out.push_str(&format!(
        "{{\"pos_x\":{px},\"pos_y\":{py},\"dist\":{dist:.1}}}"
    ));
}

/// `MakeKeys(head, tail, n, base0)`: `head + (i + base0) + tail`
/// for `i` in `0..n`.
pub fn make_keys(head: &str, tail: &str, n: usize, base0: i32) -> Vec<String> {
    (0..n)
        .map(|i| format!("{head}{}{tail}", i as i32 + base0))
        .collect()
}

/// A menu-item value as the game supplies it (the original's
/// `Dictionary<string, object>` entries).
#[derive(Debug, Clone, PartialEq)]
pub enum MenuValue {
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
}

/// A menu item: key/value pairs read through the getters below.
pub type MenuItem<'a> = [(&'a str, MenuValue)];

fn menu_lookup<'a>(item: &'a MenuItem<'a>, key: &str) -> Option<&'a MenuValue> {
    item.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
}

/// `GetBoolFromItem`: `Convert.ToBoolean` semantics with a
/// `false` fallback on any failure.
pub fn menu_get_bool(item: &MenuItem, key: &str) -> bool {
    match menu_lookup(item, key) {
        None => false,
        Some(MenuValue::Bool(b)) => *b,
        Some(MenuValue::Int(n)) => *n != 0,
        Some(MenuValue::Float(f)) => *f != 0.0,
        Some(MenuValue::Str(s)) => {
            matches!(s.trim().to_lowercase().as_str(), "true")
        }
    }
}

/// `GetIntFromItem`: `Convert.ToInt32` semantics (floats round
/// half-to-even, booleans are 1/0, strings must parse as integers)
/// with `fallback` on any failure.
pub fn menu_get_int(item: &MenuItem, key: &str, fallback: i32) -> i32 {
    match menu_lookup(item, key) {
        None => fallback,
        Some(MenuValue::Int(n)) => i32::try_from(*n).unwrap_or(fallback),
        Some(MenuValue::Float(f)) => {
            let r = f.round_ties_even();
            if r >= f64::from(i32::MIN) && r <= f64::from(i32::MAX) {
                r as i32
            } else {
                fallback
            }
        }
        Some(MenuValue::Bool(b)) => {
            if *b {
                1
            } else {
                0
            }
        }
        Some(MenuValue::Str(s)) => s.trim().parse::<i32>().unwrap_or(fallback),
    }
}

/// `GetStringFromItem`: only a genuine string value reads back;
/// anything else (including numbers) yields `""`.
pub fn menu_get_string(item: &MenuItem, key: &str) -> String {
    match menu_lookup(item, key) {
        Some(MenuValue::Str(s)) => s.clone(),
        _ => String::new(),
    }
}

/// `AppendMenuItem(item)`: the fixed 13-field menu-item object,
/// with the original's per-field defaults (index/id default 0;
/// icon and count fields default −1).
pub fn append_menu_item(out: &mut String, item: &MenuItem) {
    out.push('{');
    out.push_str(&format!("\"index\":{}", menu_get_int(item, "index", 0)));
    out.push_str(&format!(",\"id\":{}", menu_get_int(item, "id", 0)));
    out.push_str(&format!(
        ",\"text\":\"{}\"",
        escape_json(&menu_get_string(item, "text"))
    ));
    out.push_str(&format!(
        ",\"func\":\"{}\"",
        escape_json(&menu_get_string(item, "func"))
    ));
    out.push_str(&format!(
        ",\"condition_text\":\"{}\"",
        escape_json(&menu_get_string(item, "condition_text"))
    ));
    out.push_str(&format!(
        ",\"skill_id\":\"{}\"",
        escape_json(&menu_get_string(item, "skill_id"))
    ));
    out.push_str(&format!(",\"icon_x\":{}", menu_get_int(item, "icon_x", -1)));
    out.push_str(&format!(",\"icon_y\":{}", menu_get_int(item, "icon_y", -1)));
    out.push_str(&format!(
        ",\"marge_count\":{}",
        menu_get_int(item, "marge_count", -1)
    ));
    out.push_str(&format!(
        ",\"hand_uid\":\"{}\"",
        escape_json(&menu_get_string(item, "hand_uid"))
    ));
    out.push_str(&format!(
        ",\"deck_use\":{}",
        menu_get_int(item, "deck_use", -1)
    ));
    out.push_str(&format!(
        ",\"arrow_left\":{}",
        if menu_get_bool(item, "arrow_left") {
            "true"
        } else {
            "false"
        }
    ));
    out.push_str(&format!(
        ",\"arrow_right\":{}",
        if menu_get_bool(item, "arrow_right") {
            "true"
        } else {
            "false"
        }
    ));
    out.push('}');
}
