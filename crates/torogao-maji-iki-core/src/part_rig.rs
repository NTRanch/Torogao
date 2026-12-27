//! PartRig presentation (S4): runtime evaluation of the frozen
//! `sprite-part/1` documents S1 produced (DESIGN.md PartRig
//! surface; census A1/A2/A3/A6).
//!
//! The runtime consumes the frozen documents exactly as frozen:
//! sparse integer keys (milli-phase / milli-unit position /
//! milliradian Euler / milli-percent scale / stepped UV cell),
//! evaluated under the Q resolutions, which are binding:
//!
//! - Q1 ease: `easeBack > 0.001` (strict) selects easeInOutBack
//!   with `s = 1.70158 * easeBack * 1.525` and ignores `ease`;
//!   otherwise `Lerp(u, smoothstep(u), Clamp01(ease))`. Ease
//!   parameters come from the segment's FROM key; the eased
//!   output is unclamped (Back overshoot extrapolates TRS).
//! - Q2 clocks: three clocks, no single period — female pose
//!   tracks loop per-pose (frozen tick length, counter step 2),
//!   boy tracks loop per-pose with a -0.25 phase offset (frozen
//!   phase offset), reaction clips are one-shot over
//!   `durationFrames` ticks and are removed at `u >= 1`.
//! - Q5 additive composition: reaction-clip tracks compose
//!   additively onto the current tick's base-pose result, in
//!   start order; position, Euler, and scale all ADD (scale
//!   never multiplies); clip UV cells are stepped OVERRIDES.
//!
//! UV cells step, never interpolate; an "unchanged" cell
//! (frozen as -1,-1) carries the most recent set cell.
//!
//! This module is a consumer, not a second freezer: freeze-hash
//! verification is S1's gate (the documents' file SHA-256 values
//! are verified against the S1 record by the S4 gate battery).
//!
//! 0.551 corrections (MAJI-RE §§1–5, EVALUATOR-SPEC §§2–6;
//! G-35 build, 2026-12-20): boy parts with fewer than 3 keys fall
//! back to the sinusoidal S/E sampler (§1.4 / §3.5); boy keyframe
//! evaluation is channel-truncated (§1.5 / §3.6); face-swing
//! damping blends T_POS / FBodyU / FHead2 toward t=0 (§1.6);
//! boy rigs are per-rig namespaces (1001–1010 = rig 0,
//! 2001–2010 = rig 1, `BoyBase(rig) = 1000 + 1000·rig`) with
//! per-rig counters and master phase sync (§3.2); pose event
//! tracks fan out per clock and per rig with interval-crossing
//! firing and drop-on-discontinuity semantics, and Clip-type
//! keys start reaction clips (§3.3); reaction clips are
//! one-shot-clamped and re-starting a running clip resets it
//! (§3.4); the female loop fallback is L=628, not 1000 (§3.1),
//! and the boy default advance is 2.5/tick under the
//! wait/freeze/insert-clamp gates (§3.2). Keeper-critical
//! surfaces (DetChecksum, GameRng, replay/persistence byte
//! formats) are NOT implemented here or anywhere in this build.

use std::collections::BTreeMap;

// ---------------------------------------------------------------------------
// Minimal JSON reader (std-only; the frozen documents' grammar)
// ---------------------------------------------------------------------------

/// A parsed JSON value. Objects keep insertion order.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_arr(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Json::Int(i) => Some(*i),
            Json::Float(f)
                if f.fract() == 0.0 && *f >= i64::MIN as f64 && *f <= i64::MAX as f64 =>
            {
                Some(*f as i64)
            }
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

/// Parse one JSON document; trailing content is an error.
pub fn parse_json(text: &str) -> Result<Json, String> {
    let mut p = Parser {
        bytes: text.as_bytes(),
        pos: 0,
    };
    p.skip_ws();
    let value = p.value()?;
    p.skip_ws();
    if p.pos != p.bytes.len() {
        return Err(format!("trailing content at byte {}", p.pos));
    }
    Ok(value)
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Parser<'_> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }
    fn peek(&self) -> Result<u8, String> {
        self.bytes
            .get(self.pos)
            .copied()
            .ok_or_else(|| "unexpected end of input".to_string())
    }
    fn value(&mut self) -> Result<Json, String> {
        match self.peek()? {
            b'{' => self.object(),
            b'[' => self.array(),
            b'"' => Ok(Json::Str(self.string()?)),
            b't' => self.literal("true", Json::Bool(true)),
            b'f' => self.literal("false", Json::Bool(false)),
            b'n' => self.literal("null", Json::Null),
            _ => self.number(),
        }
    }
    fn literal(&mut self, word: &str, value: Json) -> Result<Json, String> {
        if self.bytes[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(value)
        } else {
            Err(format!("bad literal at byte {}", self.pos))
        }
    }
    fn object(&mut self) -> Result<Json, String> {
        self.pos += 1;
        let mut pairs = Vec::new();
        self.skip_ws();
        if self.peek()? == b'}' {
            self.pos += 1;
            return Ok(Json::Obj(pairs));
        }
        loop {
            self.skip_ws();
            let key = self.string()?;
            self.skip_ws();
            if self.peek()? != b':' {
                return Err(format!("expected ':' at byte {}", self.pos));
            }
            self.pos += 1;
            self.skip_ws();
            let value = self.value()?;
            pairs.push((key, value));
            self.skip_ws();
            match self.peek()? {
                b',' => self.pos += 1,
                b'}' => {
                    self.pos += 1;
                    return Ok(Json::Obj(pairs));
                }
                other => {
                    return Err(format!(
                        "expected ',' or '}}' at byte {}, got {other}",
                        self.pos
                    ));
                }
            }
        }
    }
    fn array(&mut self) -> Result<Json, String> {
        self.pos += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek()? == b']' {
            self.pos += 1;
            return Ok(Json::Arr(items));
        }
        loop {
            self.skip_ws();
            items.push(self.value()?);
            self.skip_ws();
            match self.peek()? {
                b',' => self.pos += 1,
                b']' => {
                    self.pos += 1;
                    return Ok(Json::Arr(items));
                }
                other => {
                    return Err(format!(
                        "expected ',' or ']' at byte {}, got {other}",
                        self.pos
                    ));
                }
            }
        }
    }
    fn string(&mut self) -> Result<String, String> {
        if self.peek()? != b'"' {
            return Err(format!("expected string at byte {}", self.pos));
        }
        self.pos += 1;
        let mut out = String::new();
        loop {
            let b = self.peek()?;
            self.pos += 1;
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let esc = self.peek()?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hi = self.hex4()?;
                            if (0xD800..0xDC00).contains(&hi) {
                                if self.peek()? == b'\\' {
                                    self.pos += 1;
                                    if self.peek()? == b'u' {
                                        self.pos += 1;
                                        let lo = self.hex4()?;
                                        let cp = 0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00);
                                        out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                                    } else {
                                        return Err("bad surrogate pair".to_string());
                                    }
                                } else {
                                    return Err("lone surrogate".to_string());
                                }
                            } else {
                                out.push(char::from_u32(hi).unwrap_or('\u{FFFD}'));
                            }
                        }
                        other => return Err(format!("bad escape {other}")),
                    }
                }
                _ => {
                    // Re-decode one UTF-8 scalar from the byte stream.
                    let start = self.pos - 1;
                    let mut end = self.pos;
                    while end < self.bytes.len() && (self.bytes[end] & 0xC0) == 0x80 {
                        end += 1;
                    }
                    let s = std::str::from_utf8(&self.bytes[start..end])
                        .map_err(|_| "invalid utf-8 in string".to_string())?;
                    out.push_str(s);
                    self.pos = end;
                }
            }
        }
    }
    fn hex4(&mut self) -> Result<u32, String> {
        let mut v: u32 = 0;
        for _ in 0..4 {
            let b = self.peek()?;
            self.pos += 1;
            v = v * 16
                + match b {
                    b'0'..=b'9' => u32::from(b - b'0'),
                    b'a'..=b'f' => u32::from(b - b'a') + 10,
                    b'A'..=b'F' => u32::from(b - b'A') + 10,
                    _ => return Err("bad \\u escape".to_string()),
                };
        }
        Ok(v)
    }
    fn number(&mut self) -> Result<Json, String> {
        let start = self.pos;
        let mut is_float = false;
        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b'0'..=b'9' | b'-' | b'+' => self.pos += 1,
                b'.' | b'e' | b'E' => {
                    is_float = true;
                    self.pos += 1;
                }
                _ => break,
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "bad number".to_string())?;
        if text.is_empty() {
            return Err(format!("expected a value at byte {start}"));
        }
        if is_float {
            text.parse::<f64>()
                .map(Json::Float)
                .map_err(|_| format!("bad number {text}"))
        } else {
            text.parse::<i64>()
                .map(Json::Int)
                .map_err(|_| format!("bad number {text}"))
        }
    }
}

// ---------------------------------------------------------------------------
// Frozen model (integers only, as frozen by S1)
// ---------------------------------------------------------------------------

/// The three Q2 clock kinds, by their frozen tags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockKind {
    FemaleLoop,
    BoyLoop,
    OneShot,
}

/// A frozen clip clock: kind + tick length + counter step +
/// phase offset, at the nominal 30 Hz of the freeze (Q2/Q9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    pub kind: ClockKind,
    pub tick_length: i64,
    pub counter_step: i64,
    pub phase_offset_milli: i64,
}

/// One frozen key, in the frozen integer quanta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrozenKey {
    pub phase_milli: i64,
    pub ease_milli: i64,
    pub ease_back_milli: i64,
    pub pos_milli: [i64; 3],
    pub euler_millirad: [i64; 3],
    pub scale_milli_pct: [i64; 3],
    /// Stepped UV cell; `None` = unchanged (frozen as -1,-1).
    pub uv_cell: Option<(i64, i64)>,
}

/// What a track animates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Trs,
    UvCell,
}

/// How a track composes (Q5): base tracks are absolute;
/// reaction-clip tracks are additive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackKind {
    Absolute,
    Additive,
}

/// One frozen part track.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub part_id: i64,
    pub label: String,
    pub channel: Channel,
    pub kind: TrackKind,
    pub keys: Vec<FrozenKey>,
}

/// One frozen event key (type / param / phase / volume).
#[derive(Clone, Debug, PartialEq)]
pub struct EventKey {
    pub phase_milli: i64,
    pub kind: i64,
    pub param: String,
    pub volume_milli: i64,
}

/// One frozen clip of a pose document.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub name: String,
    pub clock: Clock,
    pub tracks: Vec<Track>,
    pub events: Vec<EventKey>,
}

/// A pose-level event track (the SexEventClock surface, A4).
#[derive(Clone, Debug, PartialEq)]
pub struct EventTrack {
    pub label: String,
    /// The frozen clock tag (`boy-vaginal` / `boy-oral`).
    pub clock: String,
    pub keys: Vec<EventKey>,
}

/// One part of a frozen sheet.
#[derive(Clone, Debug, PartialEq)]
pub struct SheetPart {
    pub part_id: i64,
    pub name: String,
    pub home_cell: (i64, i64),
    pub pivot_milli: (i64, i64),
    pub draw_order: i64,
    pub flip_of: Option<String>,
}

/// A frozen part sheet (A3: one texture, one cell grid).
#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    pub name: String,
    pub texture: String,
    pub texture_size: (i64, i64),
    pub cell_size: (i64, i64),
    pub ppu_milli: i64,
    pub parts: Vec<SheetPart>,
}

/// A frozen pose document (`sprite-part/1`), plus its reaction
/// table (a separate runtime asset, S1 format decision Q8).
#[derive(Clone, Debug, PartialEq)]
pub struct Pose {
    pub name: String,
    pub flip_y: bool,
    /// Face-swing damping in milli-units (MAJI-RE §1.6):
    /// 0 = no damping; 1000 = damped parts sit at their t=0 pose.
    /// Absent in the frozen documents (authored per pose in the
    /// source); defaults to 0.
    pub face_motion_damp_milli: i64,
    pub freeze_sha256: String,
    pub sheet: Sheet,
    pub clips: Vec<Clip>,
    pub event_tracks: Vec<EventTrack>,
    /// trigger -> clip name, from the reaction table document.
    pub reactions: Vec<(String, String)>,
}

fn req<'a>(value: &'a Json, key: &str) -> Result<&'a Json, String> {
    value
        .get(key)
        .ok_or_else(|| format!("missing field `{key}`"))
}

fn req_str(value: &Json, key: &str) -> Result<String, String> {
    req(value, key)?
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| format!("field `{key}` is not a string"))
}

fn req_int(value: &Json, key: &str) -> Result<i64, String> {
    req(value, key)?
        .as_int()
        .ok_or_else(|| format!("field `{key}` is not an integer"))
}

fn pair(value: &Json, what: &str) -> Result<(i64, i64), String> {
    let arr = value
        .as_arr()
        .ok_or_else(|| format!("{what} is not an array"))?;
    if arr.len() != 2 {
        return Err(format!("{what} must have 2 elements"));
    }
    Ok((
        arr[0]
            .as_int()
            .ok_or_else(|| format!("{what}[0] not int"))?,
        arr[1]
            .as_int()
            .ok_or_else(|| format!("{what}[1] not int"))?,
    ))
}

fn parse_key(value: &Json) -> Result<FrozenKey, String> {
    let arr = value
        .as_arr()
        .ok_or_else(|| "key is not an array".to_string())?;
    if arr.len() != 14 {
        return Err(format!("key must have 14 fields, got {}", arr.len()));
    }
    let mut nums = [0i64; 14];
    for (i, item) in arr.iter().enumerate() {
        nums[i] = item
            .as_int()
            .ok_or_else(|| format!("key field {i} is not an integer"))?;
    }
    let uv_cell = if nums[12] == -1 && nums[13] == -1 {
        None
    } else {
        Some((nums[12], nums[13]))
    };
    Ok(FrozenKey {
        phase_milli: nums[0],
        ease_milli: nums[1],
        ease_back_milli: nums[2],
        pos_milli: [nums[3], nums[4], nums[5]],
        euler_millirad: [nums[6], nums[7], nums[8]],
        scale_milli_pct: [nums[9], nums[10], nums[11]],
        uv_cell,
    })
}

fn parse_event_key(value: &Json) -> Result<EventKey, String> {
    Ok(EventKey {
        phase_milli: req_int(value, "phase_milli")?,
        kind: req_int(value, "kind")?,
        param: req_str(value, "param")?,
        volume_milli: req_int(value, "volume_milli")?,
    })
}

fn parse_clock(value: &Json) -> Result<Clock, String> {
    let kind = match req_str(value, "kind")?.as_str() {
        "female-loop" => ClockKind::FemaleLoop,
        "boy-loop" => ClockKind::BoyLoop,
        "one-shot" => ClockKind::OneShot,
        other => return Err(format!("unknown clock kind `{other}`")),
    };
    Ok(Clock {
        kind,
        tick_length: req_int(value, "tick_length")?,
        counter_step: req_int(value, "counter_step")?,
        phase_offset_milli: req_int(value, "phase_offset_milli")?,
    })
}

impl Pose {
    /// Load a frozen pose document, with its reaction-table
    /// document if one is supplied. Structural validation only;
    /// freeze-hash verification is S1's landed gate.
    pub fn from_json(pose_text: &str, reactions_text: Option<&str>) -> Result<Pose, String> {
        let doc = parse_json(pose_text)?;
        if req_str(&doc, "format")? != "sprite-part/1" {
            return Err("not a sprite-part/1 document".to_string());
        }
        if req_str(&doc, "kind")? != "pose" {
            return Err("not a part-pose document".to_string());
        }
        let sheet_doc = req(&doc, "sheet")?;
        let mut parts = Vec::new();
        for part in req(sheet_doc, "parts")?
            .as_arr()
            .ok_or_else(|| "sheet parts not an array".to_string())?
        {
            parts.push(SheetPart {
                part_id: req_int(part, "part_id")?,
                name: req_str(part, "name")?,
                home_cell: pair(req(part, "home_cell")?, "home_cell")?,
                pivot_milli: pair(req(part, "pivot_milli")?, "pivot_milli")?,
                draw_order: req_int(part, "draw_order")?,
                flip_of: part
                    .get("flip_of")
                    .and_then(Json::as_str)
                    .map(str::to_string),
            });
        }
        let sheet = Sheet {
            name: req_str(sheet_doc, "name")?,
            texture: req_str(sheet_doc, "texture")?,
            texture_size: pair(req(sheet_doc, "texture_size")?, "texture_size")?,
            cell_size: pair(req(sheet_doc, "cell_size")?, "cell_size")?,
            ppu_milli: req_int(sheet_doc, "ppu_milli")?,
            parts,
        };
        let mut clips = Vec::new();
        for clip_doc in req(&doc, "clips")?
            .as_arr()
            .ok_or_else(|| "clips not an array".to_string())?
        {
            let mut tracks = Vec::new();
            for track_doc in req(clip_doc, "tracks")?
                .as_arr()
                .ok_or_else(|| "tracks not an array".to_string())?
            {
                let channel = match req_str(track_doc, "channel")?.as_str() {
                    "trs" => Channel::Trs,
                    "uv-cell" => Channel::UvCell,
                    other => return Err(format!("unknown channel `{other}`")),
                };
                let kind = match req_str(track_doc, "kind")?.as_str() {
                    "absolute" => TrackKind::Absolute,
                    "additive" => TrackKind::Additive,
                    other => return Err(format!("unknown track kind `{other}`")),
                };
                let mut keys = Vec::new();
                for key_doc in req(track_doc, "keys")?
                    .as_arr()
                    .ok_or_else(|| "keys not an array".to_string())?
                {
                    keys.push(parse_key(key_doc)?);
                }
                tracks.push(Track {
                    part_id: req_int(track_doc, "part_id")?,
                    label: req_str(track_doc, "label")?,
                    channel,
                    kind,
                    keys,
                });
            }
            let mut events = Vec::new();
            if let Some(event_docs) = clip_doc.get("events").and_then(Json::as_arr) {
                for event_doc in event_docs {
                    events.push(parse_event_key(event_doc)?);
                }
            }
            clips.push(Clip {
                name: req_str(clip_doc, "name")?,
                clock: parse_clock(req(clip_doc, "clock")?)?,
                tracks,
                events,
            });
        }
        let mut event_tracks = Vec::new();
        if let Some(track_docs) = doc.get("event_tracks").and_then(Json::as_arr) {
            for track_doc in track_docs {
                let mut keys = Vec::new();
                for key_doc in req(track_doc, "keys")?
                    .as_arr()
                    .ok_or_else(|| "event track keys not an array".to_string())?
                {
                    keys.push(parse_event_key(key_doc)?);
                }
                event_tracks.push(EventTrack {
                    label: req_str(track_doc, "label")?,
                    clock: req_str(track_doc, "clock")?,
                    keys,
                });
            }
        }
        let mut reactions = Vec::new();
        if let Some(text) = reactions_text {
            let rdoc = parse_json(text)?;
            if let Some(bindings) = rdoc.get("bindings").and_then(Json::as_arr) {
                for binding in bindings {
                    reactions.push((req_str(binding, "trigger")?, req_str(binding, "clip")?));
                }
            }
        }
        Ok(Pose {
            name: req_str(&doc, "name")?,
            flip_y: doc.get("flip_y").and_then(Json::as_bool).unwrap_or(false),
            face_motion_damp_milli: doc
                .get("face_motion_damp_milli")
                .and_then(Json::as_int)
                .unwrap_or(0)
                .clamp(0, 1000),
            freeze_sha256: req(req(&doc, "freeze")?, "sha256")?
                .as_str()
                .unwrap_or_default()
                .to_string(),
            sheet,
            clips,
            event_tracks,
            reactions,
        })
    }

    /// The clip with this name, if the pose carries it.
    pub fn clip(&self, name: &str) -> Option<&Clip> {
        self.clips.iter().find(|c| c.name == name)
    }

    /// The clip a reaction trigger binds to (A4 reaction table).
    pub fn reaction_clip(&self, trigger: &str) -> Option<&Clip> {
        self.reactions
            .iter()
            .find(|(t, _)| t == trigger)
            .and_then(|(_, clip_name)| self.clip(clip_name))
    }
}

// ---------------------------------------------------------------------------
// Evaluation (Q1 ease, segment selection, stepped cells)
// ---------------------------------------------------------------------------

/// The Q1 closed ease vocabulary, evaluated: Back branch
/// (strict `ease_back > 0.001`), else the linear/smooth blend.
/// Output unclamped.
#[must_use]
pub fn evaluate_ease(u: f64, ease: f64, ease_back: f64) -> f64 {
    if ease_back > 0.001 {
        let s = 1.70158 * ease_back * 1.525;
        if u < 0.5 {
            let v = 2.0 * u;
            v * v * ((s + 1.0) * v - s) / 2.0
        } else {
            let v = 2.0 * u - 2.0;
            (v * v * ((s + 1.0) * v + s) + 2.0) / 2.0
        }
    } else {
        let smooth = u * u * (3.0 - 2.0 * u);
        let e = ease.clamp(0.0, 1.0);
        u + (smooth - u) * e
    }
}

fn wrap_rad(x: f64) -> f64 {
    let pi = std::f64::consts::PI;
    x - 2.0 * pi * ((x + pi) / (2.0 * pi)).floor()
}

fn key_trs(key: &FrozenKey) -> ([f64; 3], [f64; 3], [f64; 3]) {
    let mut pos = [0.0; 3];
    let mut euler = [0.0; 3];
    let mut scale = [0.0; 3];
    for axis in 0..3 {
        pos[axis] = key.pos_milli[axis] as f64 / 1000.0;
        euler[axis] = key.euler_millirad[axis] as f64 / 1000.0;
        scale[axis] = key.scale_milli_pct[axis] as f64 / 100_000.0;
    }
    (pos, euler, scale)
}

/// Evaluate one TRS track at phase `t` in [0,1]: loop segment
/// selection with wrap, or one-shot clamping to the key range.
fn eval_trs(track: &Track, t: f64, one_shot: bool) -> ([f64; 3], [f64; 3], [f64; 3]) {
    let keys = &track.keys;
    assert!(!keys.is_empty(), "a frozen track has at least one key");
    let phase = |k: &FrozenKey| k.phase_milli as f64 / 1000.0;
    if keys.len() == 1 {
        return key_trs(&keys[0]);
    }
    // One-shot (MAJI-RE §1.3, EVALUATOR-SPEC §2.2): clamp t to
    // the key set's [min-phase, max-phase] range, then delegate
    // to the looping selection below — the clip holds its
    // first/last key outside its authored range.
    let t = if one_shot {
        let min = keys.iter().map(phase).fold(f64::INFINITY, f64::min);
        let max = keys.iter().map(phase).fold(f64::NEG_INFINITY, f64::max);
        t.clamp(min, max)
    } else {
        t
    };
    let (from, from_phase, to, to_phase) = {
        // Segment selection, scanned unsorted (MAJI-RE §1.1):
        // from = greatest phase <= t; to = smallest phase > t.
        // Before the first key the greatest-phase key serves as
        // FROM with phase -1; after the last key the
        // smallest-phase key serves as TO with phase +1.
        let mut from: Option<&FrozenKey> = None;
        let mut to: Option<&FrozenKey> = None;
        let mut greatest: &FrozenKey = &keys[0];
        let mut smallest: &FrozenKey = &keys[0];
        for key in keys {
            if phase(key) > phase(greatest) {
                greatest = key;
            }
            if phase(key) < phase(smallest) {
                smallest = key;
            }
            if phase(key) <= t && from.is_none_or(|f| phase(key) > phase(f)) {
                from = Some(key);
            }
            if phase(key) > t && to.is_none_or(|g| phase(key) < phase(g)) {
                to = Some(key);
            }
        }
        match (from, to) {
            (Some(f), Some(g)) => (f, phase(f), g, phase(g)),
            (Some(f), None) => (f, phase(f), smallest, phase(smallest) + 1.0),
            (None, Some(g)) => (greatest, phase(greatest) - 1.0, g, phase(g)),
            (None, None) => unreachable!("keys is non-empty"),
        }
    };
    let span = to_phase - from_phase;
    let u = if span <= 1e-5 {
        0.0
    } else {
        ((t - from_phase) / span).clamp(0.0, 1.0)
    };
    let w = evaluate_ease(
        u,
        from.ease_milli as f64 / 1000.0,
        from.ease_back_milli as f64 / 1000.0,
    );
    let (fp, fe, fs) = key_trs(from);
    let (tp, te, ts) = key_trs(to);
    let mut pos = [0.0; 3];
    let mut euler = [0.0; 3];
    let mut scale = [0.0; 3];
    for axis in 0..3 {
        pos[axis] = fp[axis] + (tp[axis] - fp[axis]) * w;
        scale[axis] = fs[axis] + (ts[axis] - fs[axis]) * w;
        euler[axis] = fe[axis] + wrap_rad(te[axis] - fe[axis]) * w;
    }
    (pos, euler, scale)
}

/// The stepped cell at phase `t`: the most recent key at or
/// before `t` that sets a cell, carrying "unchanged" keys;
/// loops wrap cyclically, one-shots stop at the track start.
fn eval_cell(track: &Track, t: f64, one_shot: bool) -> Option<(i64, i64)> {
    let keys = &track.keys;
    if keys.is_empty() {
        return None;
    }
    // Work in phase order (the frozen key lists are scanned
    // unsorted by the source; MAJI-RE §1.3).
    let mut order: Vec<usize> = (0..keys.len()).collect();
    order.sort_by_key(|&i| keys[i].phase_milli);
    // Stepped selection (MAJI-RE §1.3): looping form takes the
    // greatest phase <= t, falling back to the greatest-phase
    // key; one-shot takes the greatest phase <= t, falling back
    // to the smallest-phase key.
    let start_pos = {
        let mut found: Option<usize> = None;
        for (pos, &i) in order.iter().enumerate() {
            if keys[i].phase_milli as f64 / 1000.0 <= t {
                found = Some(pos);
            }
        }
        match found {
            Some(pos) => pos,
            None if one_shot => 0,
            None => order.len() - 1,
        }
    };
    // Carry "unchanged" (-1,-1) keys backwards from the start.
    for step in 0..order.len() {
        let pos = if one_shot {
            if step > start_pos {
                break;
            }
            start_pos - step
        } else {
            (start_pos + order.len() - step) % order.len()
        };
        if let Some(cell) = keys[order[pos]].uv_cell {
            return Some(cell);
        }
    }
    None
}

/// One part's composed presentation state, in frozen quanta.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ComposedPart {
    pub pos_milli: [i64; 3],
    pub euler_millirad: [i64; 3],
    pub scale_milli_pct: [i64; 3],
    pub uv_cell: Option<(i64, i64)>,
}

fn quantise_trs(pos: [f64; 3], euler: [f64; 3], scale: [f64; 3]) -> ComposedPart {
    let mut part = ComposedPart::default();
    for axis in 0..3 {
        part.pos_milli[axis] = (pos[axis] * 1000.0).round() as i64;
        part.euler_millirad[axis] = (wrap_rad(euler[axis]) * 1000.0).round() as i64;
        part.scale_milli_pct[axis] = (scale[axis] * 100_000.0).round() as i64;
    }
    part
}

/// The base part id of boy rig `rig` (MAJI-RE §3.2:
/// `BoyBase(rig) = 1000 + 1000·rig`, rigs 0..3).
#[must_use]
pub fn boy_base(rig: i64) -> i64 {
    1000 + 1000 * rig
}

/// The rig index a part id belongs to, for boy parts
/// (`part_id >= 1000`): 1001–1010 → rig 0, 2001–2010 → rig 1,
/// 3001–3010 → rig 2, 4001–4010 → rig 3 (MAJI-RE §3.2).
#[must_use]
pub fn boy_rig_index_of(part_id: i64) -> Option<i64> {
    if part_id >= 1000 {
        Some((part_id - 1000) / 1000)
    } else {
        None
    }
}

/// The part index within its boy rig (1007 → 7, 2007 → 7).
#[must_use]
pub fn boy_part_index(part_id: i64) -> Option<i64> {
    boy_rig_index_of(part_id).map(|_| part_id % 1000)
}

/// `NormalizeScaleY` (MAJI-RE §1.5): a y scale at or below
/// 0.0001 becomes 1.
#[must_use]
pub fn normalize_scale_y(y: f64) -> f64 {
    if y <= 0.0001 { 1.0 } else { y }
}

/// Resolve the S/E keys of a boy track (MAJI-RE §1.4,
/// EVALUATOR-SPEC §3.5): the key nearest phase 0 (S) and the
/// key nearest phase 0.5 (E). `None` on an empty track.
#[must_use]
pub fn try_resolve_se(keys: &[FrozenKey]) -> Option<(&FrozenKey, &FrozenKey)> {
    let nearest = |target: i64| keys.iter().min_by_key(|k| (k.phase_milli - target).abs());
    Some((nearest(0)?, nearest(500)?))
}

/// The sinusoidal S/E fallback sampler (MAJI-RE §1.4,
/// EVALUATOR-SPEC §3.5): `cycle = Sin(2π·counter/1000)/2`,
/// each channel `S·(cycle+0.5) + E·(0.5−cycle)`, where
/// `counter_phase` is `anime_counter/1000` in cycles.
#[must_use]
pub fn eval_sin_se_trs(keys: &[FrozenKey], counter_phase: f64) -> ([f64; 3], [f64; 3], [f64; 3]) {
    let (s_key, e_key) = try_resolve_se(keys).expect("a boy track has at least one key");
    let cycle = (2.0 * std::f64::consts::PI * counter_phase).sin() / 2.0;
    let (sp, se, ss) = key_trs(s_key);
    let (ep, ee, es) = key_trs(e_key);
    let mut pos = [0.0; 3];
    let mut euler = [0.0; 3];
    let mut scale = [0.0; 3];
    for axis in 0..3 {
        pos[axis] = sp[axis] * (cycle + 0.5) + ep[axis] * (0.5 - cycle);
        scale[axis] = ss[axis] * (cycle + 0.5) + es[axis] * (0.5 - cycle);
        euler[axis] = se[axis] + wrap_rad(ee[axis] - se[axis]) * (0.5 - cycle);
    }
    (pos, euler, scale)
}

/// Boy keyframe channel truncation (MAJI-RE §1.5,
/// EVALUATOR-SPEC §3.6): rotation is Euler z only; position is
/// (x, y) / `base_scale` with z forced 0; scale is x and
/// `NormalizeScaleY(y)`, and is applied only for part index 7
/// (any other part keeps the identity scale, i.e. unscaled).
#[must_use]
pub fn apply_boy_truncation(
    part_id: i64,
    pos: [f64; 3],
    euler: [f64; 3],
    scale: [f64; 3],
    base_scale: f64,
) -> ([f64; 3], [f64; 3], [f64; 3]) {
    let base_scale = if base_scale.abs() <= f64::EPSILON {
        1.0
    } else {
        base_scale
    };
    let truncated_scale = if boy_part_index(part_id) == Some(7) {
        // Only x/y are applied for part 7; z keeps the base (1).
        [scale[0], normalize_scale_y(scale[1]), 1.0]
    } else {
        [1.0, 1.0, 1.0]
    };
    (
        [pos[0] / base_scale, pos[1] / base_scale, 0.0],
        [0.0, 0.0, euler[2]],
        truncated_scale,
    )
}

/// Apply one boy clip offset at the clip's stored `lastU`
/// (MAJI-RE §4, EVALUATOR-SPEC §5 stage 9): position `+=`,
/// Euler `+=` for part indices 1..=10; scale only for part
/// index 7, only x/y, only when the offset scale is not zero,
/// z untouched. The part id is first remapped to the clip's
/// owner rig when an owner rig is set and differs.
pub fn apply_boy_clip_offset(
    parts: &mut BTreeMap<i64, ComposedPart>,
    part_id: i64,
    offset: &ComposedPart,
    owner_rig: Option<i64>,
) {
    let target_id = match owner_rig {
        Some(rig) if boy_rig_index_of(part_id) != Some(rig) => boy_base(rig) + part_id % 1000,
        _ => part_id,
    };
    let Some(index) = boy_part_index(target_id) else {
        return;
    };
    if !(1..=10).contains(&index) {
        return;
    }
    let part = parts.entry(target_id).or_insert_with(|| ComposedPart {
        pos_milli: [0; 3],
        euler_millirad: [0; 3],
        scale_milli_pct: [100_000; 3],
        uv_cell: None,
    });
    for axis in 0..3 {
        part.pos_milli[axis] += offset.pos_milli[axis];
        part.euler_millirad[axis] =
            (wrap_rad((part.euler_millirad[axis] + offset.euler_millirad[axis]) as f64 / 1000.0)
                * 1000.0)
                .round() as i64;
    }
    if index == 7 && offset.scale_milli_pct != [0; 3] {
        part.scale_milli_pct[0] += offset.scale_milli_pct[0];
        part.scale_milli_pct[1] += offset.scale_milli_pct[1];
    }
}

/// Evaluate one clip at phase `t` into per-part states (before
/// composition): absolute clips produce base states; additive
/// clips produce offsets.
pub fn eval_clip(clip: &Clip, t: f64) -> BTreeMap<i64, ComposedPart> {
    let one_shot = clip.clock.kind == ClockKind::OneShot;
    let mut out = BTreeMap::new();
    for track in &clip.tracks {
        let entry = out.entry(track.part_id).or_insert_with(|| ComposedPart {
            pos_milli: [0; 3],
            euler_millirad: [0; 3],
            scale_milli_pct: [0; 3],
            uv_cell: None,
        });
        match track.channel {
            Channel::Trs => {
                // Boy profile (MAJI-RE §1.4/§1.5, EVALUATOR-SPEC
                // §3.5/§3.6): a boy-loop track with fewer than 3
                // keys takes the sinusoidal S/E fallback; the
                // keyframe path (>= 3 keys) and the fallback both
                // pass through channel truncation.
                let (p, e, s) = if clip.clock.kind == ClockKind::BoyLoop
                    && boy_rig_index_of(track.part_id).is_some()
                {
                    let raw = if track.keys.len() < 3 {
                        // t is the boy phase (counter/L - 0.25
                        // offset); recover counter/L from the
                        // clock's frozen phase offset.
                        let counter_phase = t - clip.clock.phase_offset_milli as f64 / 1000.0;
                        eval_sin_se_trs(&track.keys, counter_phase)
                    } else {
                        eval_trs(track, t, one_shot)
                    };
                    apply_boy_truncation(track.part_id, raw.0, raw.1, raw.2, 1.0)
                } else {
                    eval_trs(track, t, one_shot)
                };
                let q = quantise_trs(p, e, s);
                entry.pos_milli = q.pos_milli;
                entry.euler_millirad = q.euler_millirad;
                entry.scale_milli_pct = q.scale_milli_pct;
                if let Some(cell) = eval_cell(track, t, one_shot) {
                    entry.uv_cell = Some(cell);
                }
            }
            Channel::UvCell => {
                if let Some(cell) = eval_cell(track, t, one_shot) {
                    entry.uv_cell = Some(cell);
                }
            }
        }
    }
    out
}

/// Compose a base frame with additive layers in start order
/// (Q5): position/Euler/scale ADD; UV cells are stepped
/// overrides. A part a layer names but the base lacks takes
/// the layer's state as its own.
pub fn compose_frame(
    base: &BTreeMap<i64, ComposedPart>,
    layers: &[BTreeMap<i64, ComposedPart>],
) -> BTreeMap<i64, ComposedPart> {
    let mut parts = base.clone();
    for layer in layers {
        for (part_id, entry) in layer {
            let part = parts.entry(*part_id).or_insert_with(|| ComposedPart {
                pos_milli: [0; 3],
                euler_millirad: [0; 3],
                scale_milli_pct: [0; 3],
                uv_cell: None,
            });
            for axis in 0..3 {
                part.pos_milli[axis] += entry.pos_milli[axis];
                part.euler_millirad[axis] = (wrap_rad(
                    (part.euler_millirad[axis] + entry.euler_millirad[axis]) as f64 / 1000.0,
                ) * 1000.0)
                    .round() as i64;
                part.scale_milli_pct[axis] += entry.scale_milli_pct[axis];
            }
            if entry.uv_cell.is_some() {
                part.uv_cell = entry.uv_cell;
            }
        }
    }
    parts
}

// ---------------------------------------------------------------------------
// Runtime: the three Q2 clocks over one pose
// ---------------------------------------------------------------------------

/// An event fired by the runtime on a tick: a pose event-track
/// key or a clip event key crossing its phase.
#[derive(Clone, Debug, PartialEq)]
pub struct FiredEvent {
    pub source: String,
    pub kind: i64,
    pub param: String,
    pub volume_milli: i64,
}

/// SexEventType kind carried by a pose event key that starts a
/// reaction clip by name (MAJI-RE §3.3: KaikanReaction=0,
/// Voice=1, Kakimoji=2, Splush=3, SE=4, Clip=5, Impact=6,
/// KaikanGain=7 — the enum order of `SexPoseData.cs:71-79`).
pub const EVENT_KIND_CLIP: i64 = 5;
/// SexEventType kind KaikanReaction (suppressed inside clips,
/// MAJI-RE §3.4).
pub const EVENT_KIND_KAIKAN_REACTION: i64 = 0;
/// SexEventType kind SE (author-gated inside clips, §3.4).
pub const EVENT_KIND_SE: i64 = 4;
/// SexEventType kind Impact (author-gated inside clips, §3.4).
pub const EVENT_KIND_IMPACT: i64 = 6;
/// SexEventType kind KaikanGain (author-gated inside clips).
pub const EVENT_KIND_KAIKAN_GAIN: i64 = 7;
/// SexEventType kind Kakimoji (the KaikanMoji UI-text event;
/// `Adv.FireSexPoseEvent` routes it to `ActionKakimoji`).
pub const EVENT_KIND_KAKIMOJI: i64 = 2;

/// Female loop fallback length (MAJI-RE §3.1: L=628 when the
/// serialized value is <= 1; 1000 in the shipped data is data,
/// not the code fallback).
pub const FEMALE_LOOP_FALLBACK: i64 = 628;
/// Boy loop fallback length (MAJI-RE §3.2: L=1000).
pub const BOY_LOOP_FALLBACK: i64 = 1000;

struct ActiveClip {
    name: String,
    frame: i64,
    fired_events: Vec<bool>,
    /// The clip's owner rig for boy-part remapping (MAJI-RE §4),
    /// when the clip was started for a specific rig.
    owner_rig: Option<i64>,
}

/// The pose runtime: female loop clock, boy loop clock
/// (gameplay-modulated advance, Q2b), and one-shot reaction
/// layers in start order (Q5). Deterministic: integer counters
/// only; the same tick sequence evaluates identically always.
pub struct PoseRuntime {
    pose: Pose,
    female_counter: i64,
    boy_counter_milli: i64,
    boy_speed_milli: i64,
    boy_clip_name: String,
    active: Vec<ActiveClip>,
    event_track_label: Option<String>,
    prev_event_phase_milli: i64,
    // --- 0.551 state (MAJI-RE §§1.6, 3.1–3.4) ---
    /// Per-rig boy counters in milli-units, keyed by rig index.
    /// Rigs absent from the map share the legacy counter above
    /// until first advanced, when they are seeded from it.
    boy_counters_milli: BTreeMap<i64, i64>,
    /// `anime_counter_wait` countdown (ticks), MAJI-RE §3.2.
    boy_wait_ticks: i64,
    /// `piston_freeze_reason`: any value freezes the boy
    /// counter, MAJI-RE §3.2.
    boy_freeze_reason: Option<String>,
    /// Piston-mode insert-turn clamp state, MAJI-RE §3.2.
    boy_piston_mode: bool,
    boy_insert_turn_granted: bool,
    /// Boy advance factors (MAJI-RE §3.2): defaults give
    /// 10 · 1 · 0.5 · (0.5·100/100) · 1 · 1 = 2.5 per tick.
    boy_piston_speedup: bool,
    boy_piston_speed_milli: i64,
    boy_piston_speed_add_milli: i64,
    boy_piston_base_speed_milli: i64,
    boy_limit_count: i64,
    boy_limit_length: i64,
    boy_piston_in: bool,
    /// Female advance gate (MAJI-RE §3.1): the counter steps
    /// only when `piston_anime > 0 || !count_reset`.
    female_count_reset: bool,
    piston_anime: i64,
    /// Per-(track, rig) previous-phase registers for event
    /// fan-out (MAJI-RE §3.3); rig -1 is the female clock.
    event_registers: BTreeMap<(String, i64), i64>,
    /// When set, every pose event track fires on its own clock
    /// (fan-out); otherwise only the selected track fires.
    event_fan_out: bool,
    /// Set by `notify_frame_discontinuity`: the next tick
    /// re-bases every event register and fires no pose-track
    /// events (drop, never catch up; MAJI-RE §3.3).
    event_drop_next: bool,
    /// Per-rig piston-view flags; a rig out of view has its
    /// event registers re-based and fires nothing (§3.3).
    boy_rig_in_view: BTreeMap<i64, bool>,
    /// `authorDrivenReactions` gate for clip-internal
    /// Impact/SE/KaikanGain events (MAJI-RE §3.4). The frozen
    /// poses are keyframe-mode author-driven poses, so this
    /// defaults to true; the gate is exercised by setting it
    /// false.
    author_driven_reactions: bool,
    face_motion_damp_milli: i64,
}

impl PoseRuntime {
    /// A runtime over `pose`: female counter 0, boy counter 0,
    /// boy base clip `base-boy`, no active reaction layers.
    pub fn new(pose: Pose) -> PoseRuntime {
        let face_motion_damp_milli = pose.face_motion_damp_milli;
        PoseRuntime {
            pose,
            female_counter: 0,
            boy_counter_milli: 0,
            boy_speed_milli: 1000,
            boy_clip_name: "base-boy".to_string(),
            active: Vec::new(),
            event_track_label: None,
            prev_event_phase_milli: 0,
            boy_counters_milli: BTreeMap::new(),
            boy_wait_ticks: 0,
            boy_freeze_reason: None,
            boy_piston_mode: false,
            boy_insert_turn_granted: false,
            boy_piston_speedup: false,
            boy_piston_speed_milli: 500,
            boy_piston_speed_add_milli: 500,
            boy_piston_base_speed_milli: 100_000,
            boy_limit_count: 0,
            boy_limit_length: 1,
            boy_piston_in: true,
            female_count_reset: false,
            piston_anime: 1,
            event_registers: BTreeMap::new(),
            event_fan_out: false,
            event_drop_next: false,
            boy_rig_in_view: BTreeMap::new(),
            author_driven_reactions: true,
            face_motion_damp_milli,
        }
    }

    pub fn pose(&self) -> &Pose {
        &self.pose
    }

    /// Select which boy base clip plays (`base-boy` or one of
    /// the authored boy state clips). Unknown names are refused.
    pub fn select_boy_clip(&mut self, name: &str) -> Result<(), String> {
        match self.pose.clip(name) {
            Some(clip) if clip.clock.kind == ClockKind::BoyLoop => {
                self.boy_clip_name = name.to_string();
                Ok(())
            }
            Some(_) => Err(format!("clip `{name}` is not a boy-loop clip")),
            None => Err(format!("no clip named `{name}`")),
        }
    }

    /// Select the pose event track that fires on the boy clock.
    pub fn select_event_track(&mut self, label: &str) -> Result<(), String> {
        if self.pose.event_tracks.iter().any(|t| t.label == label) {
            self.event_track_label = Some(label.to_string());
            self.prev_event_phase_milli = self.boy_phase_milli();
            // Seed the fan-out registers for this track at the
            // current phases, so selection itself fires nothing.
            let track = self
                .pose
                .event_tracks
                .iter()
                .find(|t| t.label == label)
                .cloned();
            if let Some(track) = track {
                for rig in self.event_clock_rigs(&track) {
                    let phase = self.event_clock_phase_milli(&track, rig);
                    self.event_registers.insert((label.to_string(), rig), phase);
                }
            }
            Ok(())
        } else {
            Err(format!("no event track labelled `{label}`"))
        }
    }

    /// Enable/disable event fan-out (MAJI-RE §3.3): when on,
    /// every pose event track fires from its own clock — female
    /// tracks from the female phase, BoyVaginal tracks from
    /// each rear rig (even rig indices; rig 0 in the shipped
    /// data), BoyOral tracks from each front rig (odd indices;
    /// rig 1 in the shipped data) — each with its own register.
    pub fn set_event_fan_out(&mut self, on: bool) {
        self.event_fan_out = on;
        if on {
            let tracks = self.pose.event_tracks.clone();
            for track in &tracks {
                for rig in self.event_clock_rigs(track) {
                    let phase = self.event_clock_phase_milli(track, rig);
                    self.event_registers
                        .entry((track.label.clone(), rig))
                        .or_insert(phase);
                }
            }
        }
    }

    /// Mark the next tick discontinuous with the previous one
    /// (a logic-frame gap): pose event registers are re-based
    /// and no pose-track keys fire for the gap — events are
    /// dropped, never caught up (MAJI-RE §3.3).
    pub fn notify_frame_discontinuity(&mut self) {
        self.event_drop_next = true;
    }

    /// Set whether a boy rig is in piston view; a rig out of
    /// view fires no events and its registers re-base (§3.3).
    pub fn set_boy_rig_in_view(&mut self, rig: i64, in_view: bool) {
        self.boy_rig_in_view.insert(rig, in_view);
    }

    /// The `anime_counter_wait` countdown gate (MAJI-RE §3.2):
    /// while it is positive the boy counters do not advance.
    pub fn set_boy_wait_ticks(&mut self, ticks: i64) {
        self.boy_wait_ticks = ticks.max(0);
    }

    /// The `piston_freeze_reason` gate (MAJI-RE §3.2): any
    /// non-`None` reason freezes the boy counters.
    pub fn set_boy_freeze_reason(&mut self, reason: Option<String>) {
        self.boy_freeze_reason = reason;
    }

    /// Piston mode + insert-turn grant for the 750-mod-1000
    /// clamp gate (MAJI-RE §3.2).
    pub fn set_boy_piston_mode(&mut self, piston_mode: bool, insert_turn_granted: bool) {
        self.boy_piston_mode = piston_mode;
        self.boy_insert_turn_granted = insert_turn_granted;
    }

    /// The boy advance factors of MAJI-RE §3.2, in milli-units
    /// (`piston_speed`, `piston_speed_add`, `piston_base_speed`
    /// — the last in milli-units of its raw value, default
    /// 100_000 = 100), plus the speedup flag, the limit-count
    /// term and the piston-IN flag.
    #[allow(clippy::too_many_arguments)]
    pub fn set_boy_piston_factors(
        &mut self,
        speed_milli: i64,
        speed_add_milli: i64,
        base_speed_milli: i64,
        speedup: bool,
        limit_count: i64,
        limit_length: i64,
        piston_in: bool,
    ) {
        self.boy_piston_speed_milli = speed_milli;
        self.boy_piston_speed_add_milli = speed_add_milli;
        self.boy_piston_base_speed_milli = base_speed_milli;
        self.boy_piston_speedup = speedup;
        self.boy_limit_count = limit_count;
        self.boy_limit_length = limit_length.max(1);
        self.boy_piston_in = piston_in;
    }

    /// The female advance gate inputs (MAJI-RE §3.1).
    pub fn set_female_gate(&mut self, count_reset: bool, piston_anime: i64) {
        self.female_count_reset = count_reset;
        self.piston_anime = piston_anime;
    }

    /// Set the face-swing damping (MAJI-RE §1.6), milli-units.
    pub fn set_face_motion_damp_milli(&mut self, damp_milli: i64) {
        self.face_motion_damp_milli = damp_milli.clamp(0, 1000);
    }

    /// Set the `authorDrivenReactions` gate (MAJI-RE §3.4).
    pub fn set_author_driven_reactions(&mut self, on: bool) {
        self.author_driven_reactions = on;
    }

    /// The counter (milli-units) of one boy rig.
    #[must_use]
    pub fn boy_counter_milli_for(&self, rig: i64) -> i64 {
        self.boy_counters_milli
            .get(&rig)
            .copied()
            .unwrap_or(self.boy_counter_milli)
    }

    /// Set one boy rig's counter (milli-units) directly.
    pub fn set_boy_counter_milli_for(&mut self, rig: i64, counter_milli: i64) {
        self.boy_counters_milli.insert(rig, counter_milli);
    }

    /// `SyncPistonPhase(master, phaseOffset)` (MAJI-RE §3.2):
    /// copy the master rig's counter to `rig`, plus a phase
    /// offset in counter milli-units.
    pub fn sync_piston_phase(&mut self, master_rig: i64, rig: i64, offset_milli: i64) {
        let master = self.boy_counter_milli_for(master_rig);
        self.boy_counters_milli.insert(rig, master + offset_milli);
    }

    /// The rig indices present in the current boy clip.
    #[must_use]
    pub fn boy_rigs_present(&self) -> Vec<i64> {
        let mut rigs: Vec<i64> = Vec::new();
        if let Some(clip) = self.pose.clip(&self.boy_clip_name) {
            for track in &clip.tracks {
                if let Some(rig) = boy_rig_index_of(track.part_id)
                    && !rigs.contains(&rig)
                {
                    rigs.push(rig);
                }
            }
        }
        rigs.sort_unstable();
        rigs
    }

    fn event_clock_rigs(&self, track: &EventTrack) -> Vec<i64> {
        match track.clock.as_str() {
            "female" => vec![-1],
            "boy-oral" => self
                .boy_rigs_present()
                .into_iter()
                .filter(|r| r % 2 == 1)
                .collect(),
            // "boy-vaginal" and any legacy label ride the rear rigs.
            _ => self
                .boy_rigs_present()
                .into_iter()
                .filter(|r| r % 2 == 0)
                .collect(),
        }
    }

    fn event_clock_phase_milli(&self, track: &EventTrack, rig: i64) -> i64 {
        if track.clock == "female" || rig < 0 {
            (self.female_phase() * 1000.0).round() as i64
        } else {
            self.boy_phase_milli_for(rig)
        }
    }

    fn boy_phase_milli_for(&self, rig: i64) -> i64 {
        let clip = self.pose.clip(&self.boy_clip_name);
        let (length, offset) = clip.map_or((BOY_LOOP_FALLBACK, -250), |c| {
            (c.clock.tick_length, c.clock.phase_offset_milli)
        });
        let length = length.max(1);
        let counter = (self.boy_counter_milli_for(rig) / 1000).rem_euclid(length);
        (counter * 1000 / length + offset).rem_euclid(1000)
    }

    /// The boy advance for one tick, in counter milli-units,
    /// under the MAJI-RE §3.2 formula at the current factors:
    /// `step · (speedup ? 3 : 1) · speed_add · GetSpeed()
    /// · (1 + ⌊4·limit_count/limit_length⌋) · (IN ? 1 : 0.6)`,
    /// scaled by the legacy gameplay speed. At the source
    /// defaults this is step·0.25 (2.5/tick for step 10).
    fn boy_advance_milli(&self, counter_step: i64) -> i64 {
        let speed = self.boy_piston_speed_milli as f64 / 1000.0;
        let speed_add = self.boy_piston_speed_add_milli as f64 / 1000.0;
        let base_speed = self.boy_piston_base_speed_milli as f64 / 1000.0;
        let get_speed = speed * base_speed / 100.0;
        let limit_term =
            1.0 + (4.0 * self.boy_limit_count as f64 / self.boy_limit_length as f64).floor();
        let advance = counter_step as f64
            * if self.boy_piston_speedup { 3.0 } else { 1.0 }
            * speed_add
            * get_speed
            * limit_term
            * if self.boy_piston_in { 1.0 } else { 0.6 }
            * (self.boy_speed_milli as f64 / 1000.0);
        (advance * 1000.0).round() as i64
    }

    /// Gameplay modulation of the boy clock (Q2b): 1000 = base
    /// rate. Bounded to [0, 4000] — the source's rate factors
    /// are small multipliers, never unbounded.
    pub fn set_boy_speed_milli(&mut self, speed_milli: i64) {
        self.boy_speed_milli = speed_milli.clamp(0, 4000);
    }

    /// Start a one-shot reaction clip by name (additive layer).
    /// Re-starting a clip that is already running resets its
    /// frame to 0 (MAJI-RE §3.4) instead of stacking a second
    /// instance.
    pub fn start_clip(&mut self, name: &str) -> Result<(), String> {
        self.start_clip_inner(name, None)
    }

    /// Start a one-shot reaction clip owned by a boy rig; its
    /// boy-part offsets are remapped to that rig (MAJI-RE §4).
    pub fn start_clip_for_rig(&mut self, name: &str, owner_rig: i64) -> Result<(), String> {
        self.start_clip_inner(name, Some(owner_rig))
    }

    fn start_clip_inner(&mut self, name: &str, owner_rig: Option<i64>) -> Result<(), String> {
        match self.pose.clip(name) {
            Some(clip) if clip.clock.kind == ClockKind::OneShot => {
                let event_count = clip.events.len();
                if let Some(layer) = self.active.iter_mut().find(|a| a.name == name) {
                    layer.frame = 0;
                    layer.fired_events = vec![false; event_count];
                    layer.owner_rig = owner_rig;
                } else {
                    self.active.push(ActiveClip {
                        name: name.to_string(),
                        frame: 0,
                        fired_events: vec![false; event_count],
                        owner_rig,
                    });
                }
                Ok(())
            }
            Some(_) => Err(format!("clip `{name}` is not a one-shot clip")),
            None => Err(format!("no clip named `{name}`")),
        }
    }

    /// Fire a reaction trigger through the pose's reaction
    /// table (A4). Returns the clip started.
    pub fn trigger(&mut self, trigger: &str) -> Result<String, String> {
        let clip_name = self
            .pose
            .reaction_clip(trigger)
            .map(|c| c.name.clone())
            .ok_or_else(|| format!("no reaction bound to trigger `{trigger}`"))?;
        self.start_clip(&clip_name)?;
        Ok(clip_name)
    }

    /// Names of the currently active one-shot layers, in start
    /// order (the Q5 composition order).
    pub fn active_clips(&self) -> Vec<&str> {
        self.active.iter().map(|a| a.name.as_str()).collect()
    }

    fn female_phase(&self) -> f64 {
        let clip = self.pose.clip("base-female");
        // MAJI-RE §3.1: L = femaleLoopLength > 1 ? it : 628.
        let length = clip
            .map_or(FEMALE_LOOP_FALLBACK, |c| {
                if c.clock.tick_length > 1 {
                    c.clock.tick_length
                } else {
                    FEMALE_LOOP_FALLBACK
                }
            })
            .max(1);
        (self.female_counter.rem_euclid(length)) as f64 / length as f64
    }

    fn boy_phase_milli(&self) -> i64 {
        // The primary rig: the smallest rig present, else rig 0.
        let rig = self.boy_rigs_present().first().copied().unwrap_or(0);
        self.boy_phase_milli_for(rig)
    }

    fn boy_phase(&self) -> f64 {
        self.boy_phase_milli() as f64 / 1000.0
    }

    /// Advance one logic tick: female counter by its frozen
    /// step, boy counter by its frozen step scaled by the
    /// gameplay speed, one-shot layers by one frame (removed
    /// at u >= 1, Q2c). Returns the events fired this tick.
    pub fn tick(&mut self) -> Vec<FiredEvent> {
        let mut fired = Vec::new();
        // Female counter (MAJI-RE §3.1): +step per tick, gated
        // on `piston_anime > 0 || !count_reset`.
        if (self.piston_anime > 0 || !self.female_count_reset)
            && let Some(clip) = self.pose.clip("base-female")
        {
            self.female_counter += clip.clock.counter_step;
        }
        // Boy counters (MAJI-RE §3.2): per rig, under the
        // wait / freeze / insert-clamp gates.
        let boy_frozen = if self.boy_wait_ticks > 0 {
            self.boy_wait_ticks -= 1;
            true
        } else {
            self.boy_freeze_reason.is_some()
        };
        if !boy_frozen && let Some(clip) = self.pose.clip(&self.boy_clip_name) {
            let advance = self.boy_advance_milli(clip.clock.counter_step);
            let length = clip.clock.tick_length.max(1);
            let rigs = self.boy_rigs_present();
            let rigs = if rigs.is_empty() { vec![0] } else { rigs };
            for rig in rigs {
                let current = self.boy_counter_milli_for(rig);
                let mut next = current + advance;
                if self.boy_piston_mode && !self.boy_insert_turn_granted {
                    // Clamp at the next counter ≡ 750 (mod 1000)
                    // boundary, scaled to the loop length.
                    let boundary_step = 750 * length / 1000;
                    if boundary_step > 0 {
                        let unit = length * 1000;
                        let cur_units = current.rem_euclid(unit);
                        let boundary = (current - cur_units) + boundary_step * 1000;
                        let boundary = if cur_units > boundary_step * 1000 {
                            boundary + unit
                        } else {
                            boundary
                        };
                        if next > boundary {
                            next = boundary;
                        }
                    }
                }
                self.boy_counters_milli.insert(rig, next);
            }
            // Keep the legacy counter mirrored at the primary rig.
            let primary = self.boy_rigs_present().first().copied().unwrap_or(0);
            self.boy_counter_milli = self.boy_counter_milli_for(primary);
        }
        // Pose event tracks (MAJI-RE §3.3): per-track clock,
        // per-rig registers, (prev, cur] interval crossing.
        let drop = self.event_drop_next;
        self.event_drop_next = false;
        let mut tracks_to_fire: Vec<EventTrack> = Vec::new();
        if self.event_fan_out {
            tracks_to_fire = self.pose.event_tracks.clone();
        } else if let Some(label) = &self.event_track_label
            && let Some(track) = self.pose.event_tracks.iter().find(|t| &t.label == label)
        {
            tracks_to_fire = vec![track.clone()];
        }
        let mut clips_to_start: Vec<String> = Vec::new();
        for track in &tracks_to_fire {
            for rig in self.event_clock_rigs(track) {
                let now = self.event_clock_phase_milli(track, rig);
                let key_reg = (track.label.clone(), rig);
                let prev = self.event_registers.get(&key_reg).copied().unwrap_or(now);
                let in_view = rig < 0 || self.boy_rig_in_view.get(&rig).copied().unwrap_or(true);
                if drop || !in_view {
                    // Re-base silently; no keys fire (§3.3).
                    self.event_registers.insert(key_reg, now);
                    continue;
                }
                for key in &track.keys {
                    let crossed = if now >= prev {
                        key.phase_milli > prev && key.phase_milli <= now
                    } else {
                        key.phase_milli > prev || key.phase_milli <= now
                    };
                    if crossed {
                        fired.push(FiredEvent {
                            source: track.label.clone(),
                            kind: key.kind,
                            param: key.param.clone(),
                            volume_milli: key.volume_milli,
                        });
                        if key.kind == EVENT_KIND_CLIP {
                            clips_to_start.push(key.param.clone());
                        }
                    }
                }
                self.event_registers.insert(key_reg, now);
            }
        }
        // Keep the legacy register in step for the selected track.
        self.prev_event_phase_milli = self.boy_phase_milli();
        // Clip-type pose event keys start reaction clips (§3.3).
        for name in clips_to_start {
            if self
                .pose
                .clip(&name)
                .is_some_and(|c| c.clock.kind == ClockKind::OneShot)
            {
                let _ = self.start_clip(&name);
            }
        }
        // One-shot layers: advance, fire clip events, retire.
        // Clip-internal gating (MAJI-RE §3.4): Clip and
        // KaikanReaction keys are suppressed inside clips;
        // Impact/SE/KaikanGain fire only under
        // authorDrivenReactions.
        let mut still_active = Vec::with_capacity(self.active.len());
        for mut layer in std::mem::take(&mut self.active) {
            let clip = self.pose.clip(&layer.name).expect("active clip exists");
            layer.frame += 1;
            let duration = clip.clock.tick_length.max(1);
            let u_milli = layer.frame * 1000 / duration;
            for (i, event) in clip.events.iter().enumerate() {
                if !layer.fired_events[i] && event.phase_milli <= u_milli {
                    layer.fired_events[i] = true;
                    let suppressed = event.kind == EVENT_KIND_CLIP
                        || event.kind == EVENT_KIND_KAIKAN_REACTION
                        || (!self.author_driven_reactions
                            && (event.kind == EVENT_KIND_IMPACT
                                || event.kind == EVENT_KIND_SE
                                || event.kind == EVENT_KIND_KAIKAN_GAIN));
                    if !suppressed {
                        fired.push(FiredEvent {
                            source: layer.name.clone(),
                            kind: event.kind,
                            param: event.param.clone(),
                            volume_milli: event.volume_milli,
                        });
                    }
                }
            }
            if layer.frame < duration {
                still_active.push(layer);
            }
        }
        self.active = still_active;
        fired
    }

    /// The composed presentation frame for the current tick:
    /// female base + boy base (disjoint part-id namespaces in
    /// the frozen documents), then the active one-shot layers
    /// additively in start order (Q5).
    pub fn evaluate(&self) -> BTreeMap<i64, ComposedPart> {
        let mut base = BTreeMap::new();
        if let Some(clip) = self.pose.clip("base-female") {
            base.append(&mut eval_clip(clip, self.female_phase()));
            // Face-swing damping (MAJI-RE §1.6): blend the
            // T_POS / FBodyU / FHead2 parts toward the same
            // track evaluated at t=0 by FaceSwingScale.
            if self.face_motion_damp_milli > 0 {
                let factor = 1.0 - (self.face_motion_damp_milli as f64 / 1000.0).clamp(0.0, 1.0);
                let at_zero = eval_clip(clip, 0.0);
                let mut targets: Vec<i64> = self
                    .pose
                    .sheet
                    .parts
                    .iter()
                    .filter(|p| {
                        p.name == "FBodyU" || p.name == "FHead2" || p.name.starts_with("T_POS")
                    })
                    .map(|p| p.part_id)
                    .collect();
                if targets.is_empty() && self.pose.sheet.parts.is_empty() {
                    targets = vec![0, 19, 10];
                }
                for part_id in targets {
                    if let (Some(cur), Some(zero)) = (base.get_mut(&part_id), at_zero.get(&part_id))
                    {
                        for axis in 0..3 {
                            cur.pos_milli[axis] = (zero.pos_milli[axis] as f64
                                + (cur.pos_milli[axis] - zero.pos_milli[axis]) as f64 * factor)
                                .round() as i64;
                            cur.scale_milli_pct[axis] = (zero.scale_milli_pct[axis] as f64
                                + (cur.scale_milli_pct[axis] - zero.scale_milli_pct[axis]) as f64
                                    * factor)
                                .round()
                                as i64;
                            let delta = wrap_rad(
                                (cur.euler_millirad[axis] - zero.euler_millirad[axis]) as f64
                                    / 1000.0,
                            );
                            cur.euler_millirad[axis] = (wrap_rad(
                                zero.euler_millirad[axis] as f64 / 1000.0 + delta * factor,
                            ) * 1000.0)
                                .round()
                                as i64;
                        }
                    }
                }
            }
        }
        // Boy base, per rig (MAJI-RE §3.2): each rig's tracks
        // evaluate at that rig's own phase.
        if let Some(clip) = self.pose.clip(&self.boy_clip_name) {
            let rigs = self.boy_rigs_present();
            if rigs.is_empty() {
                base.append(&mut eval_clip(clip, self.boy_phase()));
            } else {
                for rig in rigs {
                    let mut rig_clip = clip.clone();
                    rig_clip
                        .tracks
                        .retain(|t| boy_rig_index_of(t.part_id) == Some(rig));
                    let t = self.boy_phase_milli_for(rig) as f64 / 1000.0;
                    base.append(&mut eval_clip(&rig_clip, t));
                }
            }
        }
        // Reaction clips: female parts compose additively at
        // the current u (Q5); boy parts apply as clip offsets
        // at the previous pass's u (lastU), remapped to the
        // clip's owner rig (MAJI-RE §4).
        let mut parts = compose_frame(&base, &[]);
        for layer in &self.active {
            let clip = self.pose.clip(&layer.name).expect("active clip exists");
            let duration = clip.clock.tick_length.max(1);
            let u = layer.frame as f64 / duration as f64;
            let evaluated = eval_clip(clip, u);
            let female_layer: BTreeMap<i64, ComposedPart> = evaluated
                .iter()
                .filter(|(id, _)| boy_rig_index_of(**id).is_none())
                .map(|(id, p)| (*id, *p))
                .collect();
            parts = compose_frame(&parts, &[female_layer]);
            let last_u = if layer.frame == 0 {
                0.0
            } else {
                (layer.frame - 1) as f64 / duration as f64
            };
            if last_u != u || layer.frame == 0 {
                let boy_at_last = eval_clip(clip, last_u);
                for (part_id, offset) in &boy_at_last {
                    if boy_rig_index_of(*part_id).is_some() {
                        apply_boy_clip_offset(&mut parts, *part_id, offset, layer.owner_rig);
                    }
                }
            }
        }
        // flipY post-pass (MAJI-RE §2.2 step 5): after clips
        // have composed, the root's localScale.y is negated.
        if self.pose.flip_y
            && let Some(root) = parts.get_mut(&0)
        {
            root.scale_milli_pct[1] = -root.scale_milli_pct[1];
        }
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ease_vocabulary_matches_q1() {
        // Linear and smooth endpoints.
        assert_eq!(evaluate_ease(0.0, 0.0, 0.0), 0.0);
        assert_eq!(evaluate_ease(1.0, 0.0, 0.0), 1.0);
        assert_eq!(evaluate_ease(0.5, 1.0, 0.0), 0.5);
        // Blend(0.5) at u=0.25: halfway between u and smoothstep.
        let blend = evaluate_ease(0.25, 0.5, 0.0);
        assert!((blend - 0.203125).abs() < 1e-12, "{blend}");
        // Back overshoot at u=0.25, easeBack=1 (S1 battery value).
        let back = evaluate_ease(0.25, 0.0, 1.0);
        assert!((back - (-0.09968184)).abs() < 1e-6, "{back}");
        // Threshold is strict: easeBack = 0.001 takes the blend path.
        assert_eq!(evaluate_ease(0.25, 0.0, 0.001), 0.25);
    }

    #[test]
    fn json_parser_handles_the_frozen_grammar() {
        let value = parse_json(r#"{"a": [1, -2, "x\u0041\ud83d\ude00"], "b": null}"#).unwrap();
        assert_eq!(value.get("a").unwrap().as_arr().unwrap().len(), 3);
        assert_eq!(
            value.get("a").unwrap().as_arr().unwrap()[2].as_str(),
            Some("xA\u{1F600}")
        );
        assert!(parse_json("{} trailing").is_err());
        assert!(parse_json("").is_err());
    }

    fn synthetic_pose() -> Pose {
        let key = |phase: i64, pos_y: i64, scale: i64, uv: Option<(i64, i64)>| FrozenKey {
            phase_milli: phase,
            ease_milli: 1000,
            ease_back_milli: 0,
            pos_milli: [0, pos_y, 0],
            euler_millirad: [0, 0, 0],
            scale_milli_pct: [scale, scale, scale],
            uv_cell: uv,
        };
        let track = |part_id: i64, keys: Vec<FrozenKey>| Track {
            part_id,
            label: format!("part{part_id}"),
            channel: Channel::Trs,
            kind: TrackKind::Absolute,
            keys,
        };
        Pose {
            name: "synthetic".to_string(),
            flip_y: false,
            face_motion_damp_milli: 0,
            freeze_sha256: String::new(),
            sheet: Sheet {
                name: "sheet".to_string(),
                texture: "t".to_string(),
                texture_size: (2048, 2048),
                cell_size: (64, 64),
                ppu_milli: 100_000,
                parts: vec![],
            },
            clips: vec![
                Clip {
                    name: "base-female".to_string(),
                    clock: Clock {
                        kind: ClockKind::FemaleLoop,
                        tick_length: 1000,
                        counter_step: 2,
                        phase_offset_milli: 0,
                    },
                    tracks: vec![track(
                        1,
                        vec![
                            key(0, 0, 100_000, Some((0, 0))),
                            key(500, 100_000, 100_000, None),
                        ],
                    )],
                    events: vec![],
                },
                Clip {
                    name: "base-boy".to_string(),
                    clock: Clock {
                        kind: ClockKind::BoyLoop,
                        tick_length: 1000,
                        counter_step: 10,
                        phase_offset_milli: -250,
                    },
                    tracks: vec![track(1001, vec![key(0, 7_000, 100_000, None)])],
                    events: vec![],
                },
                Clip {
                    name: "react".to_string(),
                    clock: Clock {
                        kind: ClockKind::OneShot,
                        tick_length: 200,
                        counter_step: 1,
                        phase_offset_milli: 0,
                    },
                    tracks: vec![Track {
                        part_id: 1,
                        label: "part1".to_string(),
                        channel: Channel::Trs,
                        kind: TrackKind::Additive,
                        keys: vec![key(0, 5_000, 50_000, Some((2, 0)))],
                    }],
                    events: vec![EventKey {
                        phase_milli: 500,
                        kind: 3,
                        param: "hit".to_string(),
                        volume_milli: 1000,
                    }],
                },
            ],
            event_tracks: vec![],
            reactions: vec![("trig".to_string(), "react".to_string())],
        }
    }

    #[test]
    fn additive_scale_adds_and_uv_overrides() {
        let mut rt = PoseRuntime::new(synthetic_pose());
        // Boy clock starts at the -0.25 offset phase: the single
        // boy key evaluates regardless.
        let frame = rt.evaluate();
        assert_eq!(frame[&1001].pos_milli[1], 7_000);
        assert_eq!(rt.trigger("trig"), Ok("react".to_string()));
        let frame = rt.evaluate();
        // Q5: scale ADDs (100_000 + 50_000), never multiplies.
        assert_eq!(frame[&1].scale_milli_pct[0], 150_000);
        assert_eq!(frame[&1].pos_milli[1], 5_000);
        // UV stepped override from the additive layer.
        assert_eq!(frame[&1].uv_cell, Some((2, 0)));
    }

    #[test]
    fn one_shot_clip_fires_event_and_retires_at_u_1() {
        let mut rt = PoseRuntime::new(synthetic_pose());
        rt.start_clip("react").unwrap();
        let mut fired = Vec::new();
        for _ in 0..200 {
            fired.extend(rt.tick());
        }
        assert!(rt.active_clips().is_empty(), "clip removed at u >= 1");
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].param, "hit");
    }

    #[test]
    fn boy_phase_carries_the_quarter_offset() {
        let rt = PoseRuntime::new(synthetic_pose());
        assert_eq!(rt.boy_phase_milli(), 750);
    }

    // --- 0.551 corrections (G-35) ---

    #[test]
    fn maji_re_3_1_female_fallback_is_628_not_1000() {
        // MAJI-RE §3.1 / EVALUATOR-SPEC §4.2: fallback L=628.
        assert_eq!(FEMALE_LOOP_FALLBACK, 628);
        let mut pose = synthetic_pose();
        pose.clips.retain(|c| c.name != "base-female");
        let rt = PoseRuntime::new(pose);
        // No base-female clip: phase uses the 628 fallback
        // (counter 0 -> phase 0 regardless; the constant is the
        // assertion of record here, plus boy fallback 1000).
        assert_eq!(rt.female_phase(), 0.0);
        assert_eq!(BOY_LOOP_FALLBACK, 1000);
    }

    #[test]
    fn maji_re_3_2_boy_default_advance_is_2_5_per_tick() {
        // MAJI-RE §3.2 / EVALUATOR-SPEC §4.2: default advance
        // 2.5/tick, not 10 (step 10 x 0.5 speed_add x 0.5 speed).
        let mut rt = PoseRuntime::new(synthetic_pose());
        rt.tick();
        assert_eq!(rt.boy_counter_milli_for(0), 2_500);
        rt.tick();
        assert_eq!(rt.boy_counter_milli_for(0), 5_000);
    }

    #[test]
    fn maji_re_3_2_boy_wait_and_freeze_gates_hold_the_counter() {
        // MAJI-RE §3.2: wait countdown and freeze reason gates.
        let mut rt = PoseRuntime::new(synthetic_pose());
        rt.set_boy_wait_ticks(2);
        rt.tick();
        rt.tick();
        assert_eq!(rt.boy_counter_milli_for(0), 0);
        rt.tick();
        assert_eq!(rt.boy_counter_milli_for(0), 2_500);
        rt.set_boy_freeze_reason(Some("cum".to_string()));
        rt.tick();
        assert_eq!(rt.boy_counter_milli_for(0), 2_500);
        rt.set_boy_freeze_reason(None);
        rt.tick();
        assert_eq!(rt.boy_counter_milli_for(0), 5_000);
    }

    #[test]
    fn maji_re_3_2_boy_insert_clamp_at_750_mod_1000() {
        // MAJI-RE §3.2: in piston mode the counter clamps at
        // the next 750 (mod 1000) boundary without a turn grant.
        let mut rt = PoseRuntime::new(synthetic_pose());
        rt.set_boy_piston_mode(true, false);
        rt.set_boy_counter_milli_for(0, 749_000);
        rt.tick();
        assert_eq!(rt.boy_counter_milli_for(0), 750_000);
        rt.tick();
        assert_eq!(rt.boy_counter_milli_for(0), 750_000);
        rt.set_boy_piston_mode(true, true);
        rt.tick();
        assert_eq!(rt.boy_counter_milli_for(0), 752_500);
    }

    #[test]
    fn maji_re_1_4_boy_sin_fallback_below_3_keys() {
        // MAJI-RE §1.4 / EVALUATOR-SPEC §3.5: <3 keys -> S/E sin.
        let mut pose = synthetic_pose();
        // Boy track with 2 keys: S at phase 0 (y=0), E at 500 (y=100_000).
        pose.clips[1].tracks[0].keys = vec![
            FrozenKey {
                phase_milli: 0,
                ease_milli: 1000,
                ease_back_milli: 0,
                pos_milli: [0, 0, 0],
                euler_millirad: [0, 0, 0],
                scale_milli_pct: [100_000; 3],
                uv_cell: None,
            },
            FrozenKey {
                phase_milli: 500,
                ease_milli: 1000,
                ease_back_milli: 0,
                pos_milli: [0, 100_000, 0],
                euler_millirad: [0, 0, 0],
                scale_milli_pct: [100_000; 3],
                uv_cell: None,
            },
        ];
        let clip = pose.clip("base-boy").unwrap().clone();
        // At boy phase t: counter_phase = t+0.25. t=0.25 gives
        // counter 0.5 cycles -> sin(pi)=0 -> midpoint y=50_000.
        let frame = eval_clip(&clip, 0.25);
        assert_eq!(frame[&1001].pos_milli[1], 50_000);
        // t=0 gives counter 0.25 -> sin(pi/2)=1 -> cycle=+0.5 -> S key.
        let frame = eval_clip(&clip, 0.0);
        assert_eq!(frame[&1001].pos_milli[1], 0);
    }

    #[test]
    fn maji_re_1_5_boy_channel_truncation() {
        // MAJI-RE §1.5 / EVALUATOR-SPEC §3.6.
        let (pos, euler, scale) = apply_boy_truncation(
            1003,
            [10.0, 20.0, 30.0],
            [0.1, 0.2, 0.3],
            [2.0, 3.0, 4.0],
            1.0,
        );
        assert_eq!(pos, [10.0, 20.0, 0.0]);
        assert_eq!(euler, [0.0, 0.0, 0.3]);
        // Part index 3 is not 7: scale is not applied (identity).
        assert_eq!(scale, [1.0, 1.0, 1.0]);
        let (_, _, scale7) = apply_boy_truncation(1007, [0.0; 3], [0.0; 3], [2.0, 0.0, 9.0], 1.0);
        // Part 7: x kept, y normalised (0 -> 1), z base.
        assert_eq!(scale7, [2.0, 1.0, 1.0]);
        assert_eq!(normalize_scale_y(0.0), 1.0);
        assert_eq!(normalize_scale_y(0.5), 0.5);
    }

    #[test]
    fn maji_re_3_2_multi_rig_namespaces_and_sync() {
        // MAJI-RE §3.2: BoyBase(rig)=1000+1000*rig; namespaces
        // 1001-1010 rig 0 in source terms — in the frozen
        // documents 1001-1010 map to rig index 0 via
        // boy_rig_index_of, 2001-2010 to rig 1.
        assert_eq!(boy_base(0), 1000);
        assert_eq!(boy_base(1), 2000);
        assert_eq!(boy_rig_index_of(1001), Some(0));
        assert_eq!(boy_rig_index_of(2007), Some(1));
        assert_eq!(boy_rig_index_of(999), None);
        assert_eq!(boy_part_index(2007), Some(7));
        // Per-rig evaluation: rigs advance independently and
        // SyncPistonPhase copies master + offset.
        let mut rt = PoseRuntime::new(synthetic_pose());
        rt.set_boy_counter_milli_for(0, 100_000);
        rt.sync_piston_phase(0, 1, 50_000);
        assert_eq!(rt.boy_counter_milli_for(1), 150_000);
    }

    #[test]
    fn maji_re_1_6_face_damp_blends_toward_t_zero() {
        // MAJI-RE §1.6 / EVALUATOR-SPEC §5 stage 3.
        let mut pose = synthetic_pose();
        pose.sheet.parts = vec![SheetPart {
            part_id: 1,
            name: "FBodyU".to_string(),
            home_cell: (0, 0),
            pivot_milli: (0, 0),
            draw_order: 0,
            flip_of: None,
        }];
        // Rename the female track's part to the damped id 1 (it
        // already is part 1) and set full damping via runtime.
        let mut rt = PoseRuntime::new(pose);
        rt.set_face_motion_damp_milli(1000);
        // Advance the female counter so the undamped pose moves.
        for _ in 0..250 {
            rt.tick();
        }
        let frame = rt.evaluate();
        // At full damp the part sits at its t=0 pose (y=0).
        assert_eq!(frame[&1].pos_milli[1], 0);
    }

    #[test]
    fn maji_re_3_4_restart_resets_running_clip() {
        // MAJI-RE §3.4: re-starting the same clip+rig resets
        // its frame to 0 rather than stacking a duplicate.
        let mut rt = PoseRuntime::new(synthetic_pose());
        rt.start_clip("react").unwrap();
        for _ in 0..50 {
            rt.tick();
        }
        rt.start_clip("react").unwrap();
        assert_eq!(rt.active_clips(), vec!["react"]);
        // After reset it needs the full 200 ticks to retire.
        for _ in 0..199 {
            rt.tick();
        }
        assert_eq!(rt.active_clips(), vec!["react"]);
        rt.tick();
        assert!(rt.active_clips().is_empty());
    }

    #[test]
    fn maji_re_3_4_clip_internal_event_gating() {
        // MAJI-RE §3.4: Clip/KaikanReaction suppressed inside
        // clips; SE fires only under authorDrivenReactions.
        let mut pose = synthetic_pose();
        pose.clips[2].events = vec![
            EventKey {
                phase_milli: 500,
                kind: EVENT_KIND_CLIP,
                param: "react".to_string(),
                volume_milli: 1000,
            },
            EventKey {
                phase_milli: 500,
                kind: EVENT_KIND_SE,
                param: "se".to_string(),
                volume_milli: 1000,
            },
        ];
        let mut rt = PoseRuntime::new(pose.clone());
        rt.set_author_driven_reactions(false);
        rt.start_clip("react").unwrap();
        let mut fired = Vec::new();
        for _ in 0..200 {
            fired.extend(rt.tick());
        }
        assert!(
            fired.is_empty(),
            "both clip-internal events gated: {fired:?}"
        );
        let mut rt = PoseRuntime::new(pose);
        rt.start_clip("react").unwrap();
        let mut fired = Vec::new();
        for _ in 0..200 {
            fired.extend(rt.tick());
        }
        // SE fires under author-driven; the Clip kind never does.
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].param, "se");
    }

    #[test]
    fn maji_re_3_3_event_fan_out_and_drop_semantics() {
        // MAJI-RE §3.3 / EVALUATOR-SPEC §6: per-clock per-rig
        // firing, (prev, cur] crossing, drop on discontinuity,
        // Clip-type keys start clips.
        let mut pose = synthetic_pose();
        pose.event_tracks = vec![
            EventTrack {
                label: "rear".to_string(),
                clock: "boy-vaginal".to_string(),
                keys: vec![EventKey {
                    phase_milli: 760,
                    kind: 1,
                    param: "voice".to_string(),
                    volume_milli: 1000,
                }],
            },
            EventTrack {
                label: "clipper".to_string(),
                clock: "boy-vaginal".to_string(),
                keys: vec![EventKey {
                    phase_milli: 760,
                    kind: EVENT_KIND_CLIP,
                    param: "react".to_string(),
                    volume_milli: 1000,
                }],
            },
        ];
        // Boy phase starts at 750; one tick (advance 2.5 ->
        // phase 752/753 by integer milli) does not reach 760.
        let mut rt = PoseRuntime::new(pose.clone());
        rt.set_event_fan_out(true);
        let mut fired = Vec::new();
        for _ in 0..10 {
            fired.extend(rt.tick());
        }
        assert_eq!(fired.len(), 2, "both tracks fire once: {fired:?}");
        assert_eq!(
            rt.active_clips(),
            vec!["react"],
            "Clip key started the clip"
        );
        // Discontinuity: registers re-base, nothing fires.
        let mut rt = PoseRuntime::new(pose);
        rt.set_event_fan_out(true);
        rt.notify_frame_discontinuity();
        // Jump the counter past the key phase in one tick.
        rt.set_boy_counter_milli_for(0, 20_000);
        let fired = rt.tick();
        assert!(fired.is_empty(), "dropped, not caught up: {fired:?}");
    }

    #[test]
    fn maji_re_2_2_flip_y_post_pass_negates_root_scale_y() {
        // MAJI-RE §2.2 step 5 / EVALUATOR-SPEC §5 stage 6.
        let mut pose = synthetic_pose();
        pose.flip_y = true;
        // Give the female clip a root (part 0) track.
        pose.clips[0].tracks.push(Track {
            part_id: 0,
            label: "root".to_string(),
            channel: Channel::Trs,
            kind: TrackKind::Absolute,
            keys: vec![FrozenKey {
                phase_milli: 0,
                ease_milli: 1000,
                ease_back_milli: 0,
                pos_milli: [0; 3],
                euler_millirad: [0; 3],
                scale_milli_pct: [100_000; 3],
                uv_cell: None,
            }],
        });
        let rt = PoseRuntime::new(pose);
        let frame = rt.evaluate();
        assert_eq!(frame[&0].scale_milli_pct[1], -100_000);
    }

    #[test]
    fn evaluator_spec_2_1_unsorted_segment_selection() {
        // EVALUATOR-SPEC §2.1 / MAJI-RE §1.1: segment is
        // greatest phase <= t -> smallest phase > t, scanned
        // unsorted (keys deliberately out of order).
        let track = Track {
            part_id: 1,
            label: "unsorted".to_string(),
            channel: Channel::Trs,
            kind: TrackKind::Absolute,
            keys: vec![
                FrozenKey {
                    phase_milli: 500,
                    ease_milli: 0,
                    ease_back_milli: 0,
                    pos_milli: [0, 100_000, 0],
                    euler_millirad: [0; 3],
                    scale_milli_pct: [100_000; 3],
                    uv_cell: None,
                },
                FrozenKey {
                    phase_milli: 0,
                    ease_milli: 0,
                    ease_back_milli: 0,
                    pos_milli: [0, 0, 0],
                    euler_millirad: [0; 3],
                    scale_milli_pct: [100_000; 3],
                    uv_cell: None,
                },
            ],
        };
        let (pos, _, _) = eval_trs(&track, 0.25, false);
        assert_eq!(pos[1], 50.0);
    }

    #[test]
    fn evaluator_spec_2_2_one_shot_clamps_to_key_range() {
        // EVALUATOR-SPEC §2.2: one-shot holds end keys outside
        // the authored [min, max] phase range (unsorted keys).
        let track = Track {
            part_id: 1,
            label: "oneshot".to_string(),
            channel: Channel::Trs,
            kind: TrackKind::Absolute,
            keys: vec![
                FrozenKey {
                    phase_milli: 800,
                    ease_milli: 0,
                    ease_back_milli: 0,
                    pos_milli: [0, 80_000, 0],
                    euler_millirad: [0; 3],
                    scale_milli_pct: [100_000; 3],
                    uv_cell: None,
                },
                FrozenKey {
                    phase_milli: 200,
                    ease_milli: 0,
                    ease_back_milli: 0,
                    pos_milli: [0, 20_000, 0],
                    euler_millirad: [0; 3],
                    scale_milli_pct: [100_000; 3],
                    uv_cell: None,
                },
            ],
        };
        assert_eq!(eval_trs(&track, 0.0, true).0[1], 20.0);
        assert_eq!(eval_trs(&track, 1.0, true).0[1], 80.0);
    }

    // -- CG-8 tilt census (cure lane D, 2026-12-25) -------------------------
    //
    // The binding of record, measured at the composed level:
    // evaluate every frozen pose over a full female loop plus
    // boy/reaction activity and count composed parts whose
    // Euler X or Y is non-zero. The frozen keys carry X/Y = 0
    // on all 1,588 keys (document census in the lane record);
    // this test pins the composed-level consequence so a future
    // data change that introduces tilts fails loudly here
    // instead of silently rendering untilted.

    #[test]
    fn tilt_census_composed_euler_xy_over_frozen_poses() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/s1-in");
        let mut total_parts = 0usize;
        let mut tilted = 0usize;
        let mut z_only = 0usize;
        for pose_id in [8602, 8603, 8604, 8605] {
            let text = std::fs::read_to_string(format!("{dir}/pose-{pose_id}.json"))
                .expect("tracked S1 fixture");
            let pose = Pose::from_json(&text, None).expect("frozen pose parses");
            let mut rt = PoseRuntime::new(pose);
            for _ in 0..600 {
                rt.tick();
                for part in rt.evaluate().values() {
                    total_parts += 1;
                    if part.euler_millirad[0] != 0 || part.euler_millirad[1] != 0 {
                        tilted += 1;
                    } else if part.euler_millirad[2] != 0 {
                        z_only += 1;
                    }
                }
            }
        }
        assert!(total_parts > 10_000, "census too thin: {total_parts}");
        assert!(z_only > 0, "Z rotation must be present in the data");
        assert_eq!(
            tilted, 0,
            "shipped poses compose zero X/Y tilt; if this fails, \
             the data gained tilts and the renderer's tilt path \
             (play_main euler_rotate) is now load-bearing"
        );
    }
}
