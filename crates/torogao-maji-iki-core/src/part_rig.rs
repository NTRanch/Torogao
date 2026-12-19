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
    if one_shot {
        if t <= phase(&keys[0]) {
            return key_trs(&keys[0]);
        }
        if t >= phase(&keys[keys.len() - 1]) {
            return key_trs(&keys[keys.len() - 1]);
        }
    }
    let (from, from_phase, to, to_phase) = if one_shot {
        let mut f = &keys[0];
        let mut g = &keys[keys.len() - 1];
        for pair in keys.windows(2) {
            if phase(&pair[0]) <= t && t < phase(&pair[1]) {
                f = &pair[0];
                g = &pair[1];
                break;
            }
        }
        (f, phase(f), g, phase(g))
    } else {
        // Loop: from = greatest phase <= t (else the last key,
        // shifted -1); to = smallest phase > t (else the first
        // key, shifted +1).
        let mut from: Option<&FrozenKey> = None;
        let mut to: Option<&FrozenKey> = None;
        for key in keys {
            if phase(key) <= t {
                from = Some(key);
            } else if to.is_none() {
                to = Some(key);
            }
        }
        match (from, to) {
            (Some(f), Some(g)) => (f, phase(f), g, phase(g)),
            (Some(f), None) => {
                let g = &keys[0];
                (f, phase(f), g, phase(g) + 1.0)
            }
            (None, Some(g)) => {
                let f = &keys[keys.len() - 1];
                (f, phase(f) - 1.0, g, phase(g))
            }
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
    let mut start = if one_shot { 0usize } else { keys.len() - 1 };
    for (i, key) in keys.iter().enumerate() {
        if key.phase_milli as f64 / 1000.0 <= t {
            start = i;
        } else {
            break;
        }
    }
    for step in 0..keys.len() {
        let index = if one_shot {
            if step > start {
                break;
            }
            start - step
        } else {
            (start + keys.len() - step) % keys.len()
        };
        if let Some(cell) = keys[index].uv_cell {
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
                let (p, e, s) = eval_trs(track, t, one_shot);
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

struct ActiveClip {
    name: String,
    frame: i64,
    fired_events: Vec<bool>,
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
}

impl PoseRuntime {
    /// A runtime over `pose`: female counter 0, boy counter 0,
    /// boy base clip `base-boy`, no active reaction layers.
    pub fn new(pose: Pose) -> PoseRuntime {
        PoseRuntime {
            pose,
            female_counter: 0,
            boy_counter_milli: 0,
            boy_speed_milli: 1000,
            boy_clip_name: "base-boy".to_string(),
            active: Vec::new(),
            event_track_label: None,
            prev_event_phase_milli: 0,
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
            Ok(())
        } else {
            Err(format!("no event track labelled `{label}`"))
        }
    }

    /// Gameplay modulation of the boy clock (Q2b): 1000 = base
    /// rate. Bounded to [0, 4000] — the source's rate factors
    /// are small multipliers, never unbounded.
    pub fn set_boy_speed_milli(&mut self, speed_milli: i64) {
        self.boy_speed_milli = speed_milli.clamp(0, 4000);
    }

    /// Start a one-shot reaction clip by name (additive layer).
    pub fn start_clip(&mut self, name: &str) -> Result<(), String> {
        match self.pose.clip(name) {
            Some(clip) if clip.clock.kind == ClockKind::OneShot => {
                self.active.push(ActiveClip {
                    name: name.to_string(),
                    frame: 0,
                    fired_events: vec![false; clip.events.len()],
                });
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
        let length = clip.map_or(1000, |c| c.clock.tick_length).max(1);
        (self.female_counter.rem_euclid(length)) as f64 / length as f64
    }

    fn boy_phase_milli(&self) -> i64 {
        let clip = self.pose.clip(&self.boy_clip_name);
        let (length, offset) = clip.map_or((1000, -250), |c| {
            (c.clock.tick_length, c.clock.phase_offset_milli)
        });
        let length = length.max(1);
        let counter = (self.boy_counter_milli / 1000).rem_euclid(length);
        (counter * 1000 / length + offset).rem_euclid(1000)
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
        if let Some(clip) = self.pose.clip("base-female") {
            self.female_counter += clip.clock.counter_step;
        }
        if let Some(clip) = self.pose.clip(&self.boy_clip_name) {
            self.boy_counter_milli += clip.clock.counter_step * self.boy_speed_milli;
        }
        // Pose event track on the boy clock: fire keys whose
        // phase was crossed since the previous tick.
        if let Some(label) = self.event_track_label.clone() {
            let now = self.boy_phase_milli();
            let prev = self.prev_event_phase_milli;
            if let Some(track) = self.pose.event_tracks.iter().find(|t| t.label == label) {
                for key in &track.keys {
                    let crossed = if now >= prev {
                        key.phase_milli > prev && key.phase_milli <= now
                    } else {
                        key.phase_milli > prev || key.phase_milli <= now
                    };
                    if crossed {
                        fired.push(FiredEvent {
                            source: label.clone(),
                            kind: key.kind,
                            param: key.param.clone(),
                            volume_milli: key.volume_milli,
                        });
                    }
                }
            }
            self.prev_event_phase_milli = now;
        }
        // One-shot layers: advance, fire clip events, retire.
        let mut still_active = Vec::with_capacity(self.active.len());
        for mut layer in std::mem::take(&mut self.active) {
            let clip = self.pose.clip(&layer.name).expect("active clip exists");
            layer.frame += 1;
            let duration = clip.clock.tick_length.max(1);
            let u_milli = layer.frame * 1000 / duration;
            for (i, event) in clip.events.iter().enumerate() {
                if !layer.fired_events[i] && event.phase_milli <= u_milli {
                    layer.fired_events[i] = true;
                    fired.push(FiredEvent {
                        source: layer.name.clone(),
                        kind: event.kind,
                        param: event.param.clone(),
                        volume_milli: event.volume_milli,
                    });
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
        }
        if let Some(clip) = self.pose.clip(&self.boy_clip_name) {
            base.append(&mut eval_clip(clip, self.boy_phase()));
        }
        let layers: Vec<BTreeMap<i64, ComposedPart>> = self
            .active
            .iter()
            .map(|layer| {
                let clip = self.pose.clip(&layer.name).expect("active clip exists");
                let duration = clip.clock.tick_length.max(1);
                let u = layer.frame as f64 / duration as f64;
                eval_clip(clip, u)
            })
            .collect();
        compose_frame(&base, &layers)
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
}
