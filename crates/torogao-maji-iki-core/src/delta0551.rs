//! Maji_Iki 0.551 code-delta adaptation (programme: full-re-animation-20261219).
//!
//! Clean-room provenance: every behaviour here is specified by the
//! estate's own comprehension map for the 0.551 delta
//! (`MAJI-0551-COMPREHENSION.md`, 173 entries) and the recovered
//! source it cites. No studied-game assets, text, or code are
//! reproduced: the mechanics are re-derived as framework-free,
//! deterministic state machines and pure functions over estate-owned
//! types. Where the original couples a mechanic to a persisted byte
//! format (the replay file text, the play-log CSV, the run-trace
//! line format, the BinaryFormatter start-state blob), the format
//! itself is NOT adapted here — those 19 entries are named
//! keeper-critical exclusions in the adaptation ledger
//! (`docs/maji-0551-adaptation-ledger.md`), pending the Owner's
//! ruling. This module adapts the *mechanics* around those formats
//!
//! Correction (2026-12-20, format-recovery leg): the Owner
//! deferred the exclusion ruling and commissioned recovery of
//! the 19 entries. 17 are now RECOVERED and implemented in
//! [`crate::formats0551`]; ReplayStartState Serialize/Deserialize
//! stand PARTIALLY RECOVERED (the NRBF byte emission for the Pla
//! graph, above all `extraData`'s runtime value types, is not
//! determined by the recovered code and no real blob exists to
//! test against - see the ledger's format-recovery addendum).
//! The paragraph above stands as the record of the adaptation
//! leg's state at its landing.
//! over estate-owned structured values.
//!
//! The 0.551 part-rig semantics (boy truncation, Sin fallback,
//! multi-rig namespaces, event fan-out, clip gating, face damp) live
//! in [`crate::part_rig`] (G-35); this module carries the remaining
//! delta classes: SexPoseRig, AdvAnimFrame/AdvAnimController,
//! SexPoseRuntime, the FrameSpurt set, ReplayFiles' stage/slot
//! surface, ReplayCompat, ReplayPlayer's transport, ReplayStartState's
//! typed snapshot session, InputRecorder's non-format lifecycle,
//! PlayLog's counters, and RunTrace's session registration.

use std::collections::{BTreeMap, HashSet, VecDeque};

// ---------------------------------------------------------------------------
// SexPoseRig — the default pose-rig bone table and tree walks.
// ---------------------------------------------------------------------------

/// One rig bone: a part id, its parent part id (`-1` = root), and a
/// pivot offset. Estate-owned analogue of the original's serialised
/// bone record.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PoseBone {
    pub part_id: i32,
    pub parent_part_id: i32,
    pub pivot_offset: [f32; 2],
}

/// The pose rig: an ordered bone table. Order matters — child
/// collection and descendant walks follow table order exactly as the
/// original does.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PoseRig {
    pub bones: Vec<PoseBone>,
}

impl PoseRig {
    /// The 36-bone default table (three roots: principal `17`,
    /// face-side `19`, and the two boy roots `1001` / `2001`).
    pub fn build_default_bones() -> Vec<PoseBone> {
        const TABLE: [(i32, i32); 36] = [
            (17, -1),
            (18, 17),
            (8, 18),
            (4, 18),
            (2, 8),
            (5, 8),
            (6, 8),
            (13, 8),
            (22, 18),
            (23, 18),
            (26, 18),
            (20, 17),
            (21, 17),
            (33, 20),
            (34, 33),
            (35, 33),
            (36, 20),
            (19, -1),
            (9, 19),
            (10, 9),
            (11, 9),
            (12, 9),
            (3, 9),
            (7, 9),
            (14, 9),
            (15, 9),
            (16, 9),
            (24, 19),
            (25, 19),
            (27, 19),
            (1001, -1),
            (1002, 1001),
            (1007, 1002),
            (2001, -1),
            (2002, 2001),
            (2007, 2002),
        ];
        TABLE
            .iter()
            .map(|&(part_id, parent_part_id)| PoseBone {
                part_id,
                parent_part_id,
                pivot_offset: [0.0, 0.0],
            })
            .collect()
    }

    /// A rig holding the default bone table.
    pub fn create_default() -> Self {
        PoseRig {
            bones: Self::build_default_bones(),
        }
    }

    /// First bone with this part id, in table order.
    pub fn find(&self, part_id: i32) -> Option<&PoseBone> {
        self.bones.iter().find(|b| b.part_id == part_id)
    }

    /// Direct children of `part_id`, in table order, appended to `out`.
    pub fn collect_children(&self, part_id: i32, out: &mut Vec<i32>) {
        for bone in &self.bones {
            if bone.parent_part_id == part_id {
                out.push(bone.part_id);
            }
        }
    }

    /// The part itself followed by every descendant. Walk order
    /// matches the original's stack walk: children are pushed in
    /// table order, so the last child is visited first; a part
    /// already seen is never repeated (cycle-safe).
    pub fn self_and_descendants(&self, part_id: i32) -> Vec<i32> {
        let mut out = vec![part_id];
        let mut seen: HashSet<i32> = HashSet::from([part_id]);
        let mut stack: Vec<i32> = vec![part_id];
        let mut children: Vec<i32> = Vec::new();
        while let Some(current) = stack.pop() {
            children.clear();
            self.collect_children(current, &mut children);
            for &child in &children {
                if seen.insert(child) {
                    out.push(child);
                    stack.push(child);
                }
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------
// AdvAnimFrame / AdvAnimController — the ADV animation mini-language.
// ---------------------------------------------------------------------------

/// One ADV animation frame: an image id, a duration in ticks, and the
/// voice / SE / shake / breathe effect fields the duration suffix
/// grammar fills in. `-1` means "unset" for every leveled field.
#[derive(Clone, Debug, PartialEq)]
pub struct AdvAnimFrame {
    pub image_id: i32,
    pub duration: i32,
    pub aegi_voice_chara: i32,
    pub aegi_voice_level: i32,
    pub iku_voice_chara: i32,
    pub iku_voice_level: i32,
    pub iku_fin_voice_chara: i32,
    pub iku_fin_voice_level: i32,
    pub oho_voice_chara: i32,
    pub oho_voice_level: i32,
    pub aegi_voice_soft: bool,
    pub iku_voice_soft: bool,
    pub iku_fin_voice_soft: bool,
    pub oho_voice_soft: bool,
    pub voice_every: i32,
    pub se_piston_level: i32,
    pub se_bukkake_level: i32,
    pub se_gucyu_level: i32,
    pub se_shiofuki_level: i32,
    pub one_shot_se_id: String,
    pub one_shot_se_volume: i32,
    pub shake_yoko: i32,
    pub shake_tate: i32,
    pub shake_scale: i32,
    pub breathe: i32,
}

impl Default for AdvAnimFrame {
    fn default() -> Self {
        AdvAnimFrame {
            image_id: 0,
            duration: 0,
            aegi_voice_chara: -1,
            aegi_voice_level: -1,
            iku_voice_chara: -1,
            iku_voice_level: -1,
            iku_fin_voice_chara: -1,
            iku_fin_voice_level: -1,
            oho_voice_chara: -1,
            oho_voice_level: -1,
            aegi_voice_soft: false,
            iku_voice_soft: false,
            iku_fin_voice_soft: false,
            oho_voice_soft: false,
            voice_every: 1,
            se_piston_level: -1,
            se_bukkake_level: -1,
            se_gucyu_level: -1,
            se_shiofuki_level: -1,
            one_shot_se_id: String::new(),
            one_shot_se_volume: -1,
            shake_yoko: -1,
            shake_tate: -1,
            shake_scale: -1,
            breathe: -1,
        }
    }
}

impl AdvAnimFrame {
    /// Voice gating: with `voice_every > 1` a voice fires only on
    /// passes divisible by it; otherwise every pass.
    pub fn voice_on_pass(&self, pass: i32) -> bool {
        if self.voice_every > 1 {
            return pass % self.voice_every == 0;
        }
        true
    }
}

/// Parse the leading signed integer of a duration token (the
/// original's `TryParse` over the digit run; no digits = 0).
fn leading_int(s: &str) -> (i32, usize) {
    let bytes = s.as_bytes();
    let mut i = 0;
    if i < bytes.len() && bytes[i] == b'-' {
        i += 1;
    }
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    let value: i32 = s[..i].parse().unwrap_or(0);
    (value, i)
}

/// The single-character level after a two/three-letter effect code:
/// `Some(digit)` when the character at `at` exists and is in range.
fn level_at(text: &str, at: usize, max: u8) -> Option<i32> {
    let b = *text.as_bytes().get(at)?;
    if b.is_ascii_digit() && b - b'0' <= max {
        Some((b - b'0') as i32)
    } else {
        None
    }
}

/// The duration-with-effects grammar: a leading integer duration,
/// then any of the effect codes (`yy`/`ty`/`ky`/`br` shake+breathe
/// levels 0..=2, `gc`/`pt`/`bk`/`sio` SE levels, `ae`/`ik`/`if`/`oo`
/// voice chara+level with optional soft `w`, `/N` voice-every, and
/// `seNNNNN` one-shot SE id with optional `vNNN` volume). Each code
/// is located by first substring occurrence, exactly as the original
/// scans it. Returns the duration.
pub fn parse_duration_with_effects(duration_str: &str, frame: &mut AdvAnimFrame) -> i32 {
    if duration_str.is_empty() {
        return 0;
    }
    let (result, used) = leading_int(duration_str);
    let text = &duration_str[used..];
    if text.is_empty() {
        return result;
    }
    if let Some(pos) = text.find("yy") {
        if let Some(v) = level_at(text, pos + 2, 2) {
            frame.shake_yoko = v;
        }
    }
    if let Some(pos) = text.find("ty") {
        if let Some(v) = level_at(text, pos + 2, 2) {
            frame.shake_tate = v;
        }
    }
    if let Some(pos) = text.find("ky") {
        if let Some(v) = level_at(text, pos + 2, 2) {
            frame.shake_scale = v;
        }
    }
    if let Some(pos) = text.find("br") {
        if let Some(v) = level_at(text, pos + 2, 2) {
            frame.breathe = v;
        }
    }
    for (code, slot) in [
        ("gc", &mut frame.se_gucyu_level),
        ("pt", &mut frame.se_piston_level),
        ("bk", &mut frame.se_bukkake_level),
    ] {
        if let Some(pos) = text.find(code) {
            *slot = level_at(text, pos + 2, 9).unwrap_or(0);
        }
    }
    if let Some(pos) = text.find("sio") {
        frame.se_shiofuki_level = level_at(text, pos + 3, 9).unwrap_or(0);
    }
    // Voice codes: chara digit 0..=5 then level digit, optional 'w'/'W' soft.
    let voice = |code: &str, chara: &mut i32, level: &mut i32, soft: &mut bool| {
        if let Some(pos) = text.find(code) {
            let c = level_at(text, pos + 2, 5);
            let l = level_at(text, pos + 3, 9);
            if let (Some(c), Some(l)) = (c, l) {
                *chara = c;
                *level = l;
                if let Some(&b) = text.as_bytes().get(pos + 4) {
                    if b == b'w' || b == b'W' {
                        *soft = true;
                    }
                }
            }
        }
    };
    voice(
        "ae",
        &mut frame.aegi_voice_chara,
        &mut frame.aegi_voice_level,
        &mut frame.aegi_voice_soft,
    );
    voice(
        "ik",
        &mut frame.iku_voice_chara,
        &mut frame.iku_voice_level,
        &mut frame.iku_voice_soft,
    );
    voice(
        "if",
        &mut frame.iku_fin_voice_chara,
        &mut frame.iku_fin_voice_level,
        &mut frame.iku_fin_voice_soft,
    );
    voice(
        "oo",
        &mut frame.oho_voice_chara,
        &mut frame.oho_voice_level,
        &mut frame.oho_voice_soft,
    );
    if let Some(pos) = text.find('/') {
        if let Some(v) = level_at(text, pos + 1, 9) {
            if v >= 2 {
                frame.voice_every = v;
            }
        }
    }
    if let Some(pos) = text.find("se") {
        let id_start = pos + 2;
        let bytes = text.as_bytes();
        if id_start + 5 <= bytes.len()
            && bytes[id_start..id_start + 5]
                .iter()
                .all(|b| b.is_ascii_digit())
        {
            frame.one_shot_se_id = text[id_start..id_start + 5].to_string();
            let vpos = id_start + 5;
            if vpos < bytes.len() && (bytes[vpos] == b'v' || bytes[vpos] == b'V') {
                let mut k = vpos + 1;
                while k < bytes.len() && k - vpos <= 3 && bytes[k].is_ascii_digit() {
                    k += 1;
                }
                if k > vpos + 1 {
                    frame.one_shot_se_volume = text[vpos + 1..k].parse().unwrap_or(-1);
                }
            }
        }
    }
    result
}

/// Split an animation string's tail directive: a trailing
/// `|ONCE` or `|LOOP...` segment is the tail; anything else leaves
/// the string whole with an empty tail.
pub fn split_anime_tail(s: &str) -> (&str, String) {
    if s.is_empty() {
        return (s, String::new());
    }
    let Some(idx) = s.rfind('|') else {
        return (s, String::new());
    };
    let candidate = s[idx + 1..].trim();
    if candidate.is_empty() {
        return (s, String::new());
    }
    let upper = candidate.to_uppercase();
    if upper != "ONCE" && !upper.starts_with("LOOP") {
        return (s, String::new());
    }
    (&s[..idx], candidate.to_string())
}

/// The loop-back frame index named by a `LOOP` tail
/// (`LOOP`, then optional separators `:`, `=`, `：`, `#`, `＃`).
pub fn try_loop_back_frame_index(tail: &str) -> Option<i32> {
    let text = tail.trim();
    if !text.to_uppercase().starts_with("LOOP") {
        return None;
    }
    let rest = text[4..]
        .trim()
        .trim_start_matches([':', '=', '：'])
        .trim()
        .trim_start_matches(['#', '＃'])
        .trim();
    rest.parse().ok()
}

/// The shake/breathe offset computation's result.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShakeOffsets {
    pub offset_x: f32,
    pub offset_y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub active: bool,
}

/// The ADV animation player: a frame list plus the playhead state.
/// One tick per update; durations count ticks.
#[derive(Clone, Debug)]
pub struct AdvAnimController {
    pub frames: Vec<AdvAnimFrame>,
    pub is_loop: bool,
    pub loop_start_index: i32,
    pub current_frame_index: i32,
    pub frame_counter: i32,
    pub is_playing: bool,
    pub frame_changed: bool,
    pub loop_count: i32,
    pub shake_timer: f32,
    parsed_playing: bool,
}

impl Default for AdvAnimController {
    fn default() -> Self {
        AdvAnimController {
            frames: Vec::new(),
            is_loop: true,
            loop_start_index: 0,
            current_frame_index: 0,
            frame_counter: 0,
            is_playing: true,
            frame_changed: false,
            loop_count: 0,
            shake_timer: 0.0,
            parsed_playing: true,
        }
    }
}

impl AdvAnimController {
    /// Image id of the current frame; 0 when there are no frames.
    pub fn current_image_id(&self) -> i32 {
        if self.frames.is_empty() {
            return 0;
        }
        self.frames[self.current_frame_index as usize].image_id
    }

    /// The current frame, if any.
    pub fn current_frame(&self) -> Option<&AdvAnimFrame> {
        if self.frames.is_empty() {
            None
        } else {
            Some(&self.frames[self.current_frame_index as usize])
        }
    }

    /// Advance one tick. A frame holds until its duration elapses;
    /// at the end of the list the playhead loops to
    /// `loop_start_index` (counting the loop) or, for a ONCE
    /// animation, parks on the last frame and stops — with
    /// `frame_changed` cleared, as the original does.
    pub fn update(&mut self) {
        if !self.is_playing || self.frames.is_empty() {
            return;
        }
        self.frame_changed = false;
        self.shake_timer += 1.0;
        self.frame_counter += 1;
        if self.frame_counter < self.frames[self.current_frame_index as usize].duration {
            return;
        }
        self.frame_counter = 0;
        self.current_frame_index += 1;
        self.frame_changed = true;
        if self.current_frame_index >= self.frames.len() as i32 {
            if self.is_loop {
                self.current_frame_index =
                    self.loop_start_index.clamp(0, self.frames.len() as i32 - 1);
                self.loop_count += 1;
            } else {
                self.current_frame_index = self.frames.len() as i32 - 1;
                self.is_playing = false;
                self.frame_changed = false;
            }
        }
    }

    /// Shake/breathe offsets for the current frame. Horizontal and
    /// scale shake run on the frame counter; breathe runs on the
    /// (never-reset-except-restart) shake timer and also lifts
    /// `offset_y`. Levels outside 0..=2 contribute nothing.
    pub fn compute_shake(&self) -> ShakeOffsets {
        let mut out = ShakeOffsets {
            offset_x: 0.0,
            offset_y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            active: false,
        };
        let Some(frame) = self.current_frame() else {
            return out;
        };
        let timer = self.shake_timer;
        let counter = self.frame_counter as f32;
        if (0..=2).contains(&frame.shake_yoko) {
            const AMP: [f32; 3] = [0.003, 0.006, 0.012];
            const FREQ: [f32; 3] = [0.15, 0.2, 0.25];
            let i = frame.shake_yoko as usize;
            out.offset_x = (counter * FREQ[i]).sin() * AMP[i];
            out.active = true;
        }
        if (0..=2).contains(&frame.shake_tate) {
            const AMP: [f32; 3] = [0.002, 0.004, 0.008];
            const FREQ: [f32; 3] = [0.15, 0.2, 0.25];
            let i = frame.shake_tate as usize;
            out.offset_y = (counter * FREQ[i]).sin() * AMP[i];
            out.active = true;
        }
        if (0..=2).contains(&frame.shake_scale) {
            const AMP: [f32; 3] = [0.01, 0.02, 0.04];
            const FREQ: [f32; 3] = [0.1, 0.15, 0.2];
            let i = frame.shake_scale as usize;
            let v = (counter * FREQ[i]).sin() * AMP[i];
            out.scale_x = 1.0 + v;
            out.scale_y = 1.0 + v;
            out.active = true;
        }
        if (0..=2).contains(&frame.breathe) {
            const AMP: [f32; 3] = [0.004, 0.015, 0.025];
            const FREQ: [f32; 3] = [0.03, 0.07, 0.1];
            let i = frame.breathe as usize;
            let v = (timer * FREQ[i]).sin() * AMP[i];
            out.scale_y = 1.0 + v;
            out.offset_y += v * 0.3;
            out.active = true;
        }
        out
    }

    /// Back to the first frame; playing state returns to whatever
    /// the last parse decided.
    pub fn restart(&mut self) {
        self.current_frame_index = 0;
        self.frame_counter = 0;
        self.loop_count = 0;
        self.shake_timer = 0.0;
        self.frame_changed = false;
        self.is_playing = self.parsed_playing;
    }

    /// Parse an animation string and remember the resulting playing
    /// state for [`AdvAnimController::restart`].
    pub fn parse(&mut self, anim_data: Option<&str>) {
        self.parse_core(anim_data);
        self.parsed_playing = self.is_playing;
    }

    fn parse_core(&mut self, anim_data: Option<&str>) {
        self.frames.clear();
        self.current_frame_index = 0;
        self.frame_counter = 0;
        self.loop_count = 0;
        self.is_playing = true;
        self.is_loop = true;
        self.loop_start_index = 0;
        let hidden = AdvAnimFrame {
            image_id: 0,
            duration: 1,
            ..Default::default()
        };
        match anim_data {
            None => {
                self.frames.push(hidden);
                self.is_playing = false;
            }
            Some(data) if data.trim() == "非表示" || data.is_empty() => {
                self.frames.push(hidden);
                self.is_playing = false;
            }
            Some(data) => {
                let (body, tail) = split_anime_tail(data);
                if tail.trim().to_uppercase() == "ONCE" {
                    self.is_loop = false;
                }
                let loop_back = try_loop_back_frame_index(&tail);
                let parts: Vec<&str> = body.split('|').collect();
                if parts.len() == 1 {
                    if let Ok(id) = parts[0].parse::<i32>() {
                        self.frames.push(AdvAnimFrame {
                            image_id: id,
                            duration: 1,
                            ..Default::default()
                        });
                        self.is_playing = false;
                        return;
                    }
                }
                let mut i = 0;
                while i < parts.len() {
                    if i + 1 < parts.len() {
                        if let Ok(id) = parts[i].parse::<i32>() {
                            let mut frame = AdvAnimFrame {
                                image_id: id,
                                ..Default::default()
                            };
                            frame.duration = parse_duration_with_effects(parts[i + 1], &mut frame);
                            if frame.duration > 0 {
                                self.frames.push(frame);
                            }
                        }
                    }
                    i += 2;
                }
                if self.frames.is_empty() {
                    self.frames.push(hidden);
                    self.is_playing = false;
                }
                if let Some(frame_index) = loop_back {
                    if frame_index >= 0 && (frame_index as usize) < self.frames.len() {
                        self.loop_start_index = frame_index;
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// SexPoseRuntime — the pose-data variant/cache surface and editor state.
// ---------------------------------------------------------------------------

/// How a pose data set plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PosePlayMode {
    Sequence,
    Keyframe,
}

/// The pose data the runtime reads: an estate-owned record standing
/// in for the original's asset type.
#[derive(Clone, Debug, PartialEq)]
pub struct PoseData {
    pub name: String,
    pub flip_y: bool,
    pub base_pos: [f32; 3],
    pub play_mode: PosePlayMode,
    pub author_driven_reactions: bool,
}

pub const SEIKOU_ROOM_RESOURCE: &str = "SexPose/SeikouRoom";
pub const SEIKOU_ROOM_VARIANT_DIR: &str = "SexPose/";
pub const SEIKOU_ROOM_DEFAULT_NAME: &str = "SeikouRoom";

/// Editor direct-manipulation selection: changing the selected part
/// bumps the epoch; re-selecting the same part does not.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorSelection {
    pub part_id: i32,
    pub mode: i32,
    pub clip_index: i32,
    pub clip_anchor_t: f32,
    pub epoch: i32,
}

impl Default for EditorSelection {
    fn default() -> Self {
        EditorSelection {
            part_id: i32::MIN,
            mode: 0,
            clip_index: -1,
            clip_anchor_t: 0.0,
            epoch: 0,
        }
    }
}

impl EditorSelection {
    pub fn set_part(&mut self, part_id: i32) {
        if self.part_id != part_id {
            self.part_id = part_id;
            self.epoch += 1;
        }
    }
}

/// The pose runtime: a lazily loaded base data set plus an optional
/// named variant that shadows it. Loading goes through a caller
/// provider (the surface's resource seam), so the state machine is
/// framework-free and testable.
pub struct PoseRuntime<L: FnMut(&str) -> Option<PoseData>> {
    loader: L,
    base: Option<PoseData>,
    load_tried: bool,
    variant: Option<PoseData>,
    variant_name: String,
    pub editor: EditorSelection,
    pub scrub_hold: bool,
    pub scrub_t: f32,
    pub progress_freeze: bool,
}

impl<L: FnMut(&str) -> Option<PoseData>> PoseRuntime<L> {
    pub fn new(loader: L) -> Self {
        PoseRuntime {
            loader,
            base: None,
            load_tried: false,
            variant: None,
            variant_name: String::new(),
            editor: EditorSelection::default(),
            scrub_hold: false,
            scrub_t: 0.0,
            progress_freeze: false,
        }
    }

    /// The active data: the variant when one is set, else the base
    /// (loaded once, on first ask).
    pub fn data(&mut self) -> Option<&PoseData> {
        if self.variant.is_some() {
            return self.variant.as_ref();
        }
        if !self.load_tried {
            self.load_tried = true;
            self.base = (self.loader)(SEIKOU_ROOM_RESOURCE);
        }
        self.base.as_ref()
    }

    /// Select a variant by name. The default name (or empty) clears
    /// the variant and succeeds; a name the provider cannot load
    /// fails and leaves the current variant untouched.
    pub fn set_variant(&mut self, name: &str) -> bool {
        if name.is_empty() || name == SEIKOU_ROOM_DEFAULT_NAME {
            self.variant = None;
            self.variant_name = String::new();
            return true;
        }
        let path = format!("{SEIKOU_ROOM_VARIANT_DIR}{name}");
        match (self.loader)(&path) {
            Some(data) => {
                self.variant = Some(data);
                self.variant_name = name.to_string();
                true
            }
            None => false,
        }
    }

    pub fn variant_name(&self) -> &str {
        &self.variant_name
    }

    pub fn is_flip_y(&mut self) -> bool {
        self.data().map(|d| d.flip_y).unwrap_or(false)
    }

    /// Forget the base load and re-resolve the variant; a variant
    /// that no longer loads is dropped (name cleared).
    pub fn reload(&mut self) {
        self.load_tried = false;
        self.base = None;
        if !self.variant_name.is_empty() {
            let path = format!("{SEIKOU_ROOM_VARIANT_DIR}{}", self.variant_name);
            self.variant = (self.loader)(&path);
            if self.variant.is_none() {
                self.variant_name = String::new();
            }
        }
    }

    pub fn base_pos(&mut self, fallback: [f32; 3]) -> [f32; 3] {
        self.data().map(|d| d.base_pos).unwrap_or(fallback)
    }

    pub fn is_keyframe_mode(&mut self) -> bool {
        self.data()
            .map(|d| d.play_mode == PosePlayMode::Keyframe)
            .unwrap_or(false)
    }

    /// Author-driven reactions exist only in keyframe mode.
    pub fn is_author_reactions(&mut self) -> bool {
        self.data()
            .map(|d| d.play_mode == PosePlayMode::Keyframe && d.author_driven_reactions)
            .unwrap_or(false)
    }

    /// The clip-edit U coordinate: the scrub position relative to
    /// the clip anchor, scaled so one female loop (`fem_loop`,
    /// defaulting to 628 when not above 1) spans `clip_dur` clips.
    pub fn compute_clip_edit_u(&self, fem_loop: f32, clip_dur: i32) -> f32 {
        let dur = clip_dur.max(1) as f32;
        let scale = (if fem_loop > 1.0 { fem_loop } else { 628.0 }) / dur;
        ((self.scrub_t - self.editor.clip_anchor_t) * scale).clamp(0.0, 1.0)
    }
}

// ---------------------------------------------------------------------------
// FrameSpurt — the linked/burst drip overlay state (renderer-free model).
// ---------------------------------------------------------------------------

/// Parameters one frame-cell spurt is set with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpurtParams {
    pub linked: bool,
    pub interval: i32,
    pub ticks: i32,
    pub max_on: i32,
    pub span_pct: i32,
}

/// The counter snapshot the linked mode reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameCounterSnapshot {
    pub generation: i32,
    pub delta_a: f64,
    pub ticks: i32,
    pub stepped: bool,
    pub counting: bool,
    pub active_count: bool,
}

/// The spurt overlay's state machine: 20 slots, an xorshift RNG
/// seeded per set, a non-linked interval/burst cycle, and the
/// linked mode driven by a frame counter's generation changes.
/// Rendering (meshes/materials) is the surface's job; this is the
/// deterministic state the renderer reads.
#[derive(Clone, Debug)]
pub struct FrameSpurt {
    built: bool,
    active: bool,
    params: SpurtParams,
    slots: [i32; 20],
    slot_counts: [i32; 20],
    slot_ticks: [i32; 20],
    rng: u32,
    wait: i32,
    once_fired: bool,
    link_gen: i32,
    link_level: f32,
    link_interval: f32,
    due: f32,
    link_planned: i32,
    link_fired: i32,
    cool: i32,
}

impl Default for FrameSpurt {
    fn default() -> Self {
        FrameSpurt {
            built: false,
            active: false,
            params: SpurtParams {
                linked: false,
                interval: 0,
                ticks: 1,
                max_on: 1,
                span_pct: 0,
            },
            slots: [-1; 20],
            slot_counts: [0; 20],
            slot_ticks: [0; 20],
            rng: 1,
            wait: 0,
            once_fired: false,
            link_gen: -1,
            link_level: 0.0,
            link_interval: 1.0,
            due: 0.0,
            link_planned: 0,
            link_fired: 0,
            cool: 0,
        }
    }
}

/// The level curve: logarithmic between the point thresholds,
/// clamped to `1..=max_level`.
pub fn spurt_level(delta: f64, pt_min: i32, pt_max: i32, max_level: i32) -> f32 {
    let max_level = max_level.clamp(1, 20);
    let lo = pt_min.max(1) as f64;
    let hi = (pt_min + 1).max(pt_max) as f64;
    if delta <= lo {
        return 1.0;
    }
    let t = (delta / lo).ln() / (hi / lo).ln();
    1.0 + (max_level - 1) as f32 * (t as f32).clamp(0.0, 1.0)
}

impl FrameSpurt {
    pub fn built(&self) -> bool {
        self.built
    }

    pub fn active(&self) -> bool {
        self.active
    }

    pub fn params(&self) -> SpurtParams {
        self.params
    }

    /// Mark the overlay built (the surface calls this once its
    /// renderer resources exist). Building twice is a no-op.
    pub fn build(&mut self, resources_available: bool) {
        if self.built || !resources_available {
            return;
        }
        self.built = true;
    }

    fn rand(&mut self, n: i32) -> i32 {
        if n <= 1 {
            return 0;
        }
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x % n as u32) as i32
    }

    /// Set the spurt's parameters for a frame index. Re-setting the
    /// same effective parameters keeps the cycle running; a change
    /// reseeds the RNG from the frame index and re-arms the wait.
    /// In linked mode the interval/ticks/max_on are driven by the
    /// counter instead, so they are not overwritten here.
    pub fn set(&mut self, seed_idx: i32, params: SpurtParams) {
        if !self.built {
            return;
        }
        let ticks = params.ticks.max(1);
        let max_on = params.max_on.clamp(1, 20);
        let interval = params.interval.max(0);
        let span_pct = params.span_pct.clamp(0, 100);
        let unchanged = self.active
            && self.params.linked == params.linked
            && self.params.span_pct == span_pct
            && (params.linked
                || (self.params.interval == interval
                    && self.params.ticks == ticks
                    && self.params.max_on == max_on));
        self.params.linked = params.linked;
        self.params.span_pct = span_pct;
        if !params.linked {
            self.params.interval = interval;
            self.params.ticks = ticks;
            self.params.max_on = max_on;
        }
        if !unchanged {
            let seed = (seed_idx as u32).wrapping_mul(2_654_435_761) ^ 2_654_435_769;
            self.rng = if seed == 0 { 1 } else { seed };
            self.wait = if self.params.interval > 0 {
                self.rand(self.params.interval / 2 + 1)
            } else {
                0
            };
            self.once_fired = false;
            if !params.linked {
                self.link_gen = -1;
                self.due = 0.0;
                self.cool = 0;
            }
        }
        self.active = true;
    }

    /// Hide: deactivate and stop every slot.
    pub fn hide(&mut self) {
        self.active = false;
        for i in 0..20 {
            self.stop_slot(i);
        }
    }

    fn stop_slot(&mut self, i: usize) {
        self.slots[i] = -1;
        self.slot_counts[i] = 0;
    }

    fn fire(&mut self) -> bool {
        let on = self.slots.iter().filter(|&&f| f >= 0).count() as i32;
        let Some(slot) = self.slots.iter().position(|&f| f < 0) else {
            return false;
        };
        if on >= self.params.max_on {
            return false;
        }
        self.slots[slot] = 0;
        self.slot_counts[slot] = 0;
        let jitter = 700 + self.rand(601);
        self.slot_ticks[slot] = (self.params.ticks * jitter / 1000).max(1);
        true
    }

    /// Advance one tick. Returns how many slots fired this tick.
    /// Slot frames advance through 5 cells then stop; the linked
    /// mode follows the counter snapshot; the plain mode fires on
    /// its interval (with jitter), or exactly once when the
    /// interval is 0.
    pub fn tick(&mut self, counter: Option<&FrameCounterSnapshot>, burst_gap: i32) -> i32 {
        if !self.built || !self.active {
            return 0;
        }
        let mut fired = 0;
        for i in 0..20 {
            if self.slots[i] < 0 {
                continue;
            }
            self.slot_counts[i] += 1;
            if self.slot_counts[i] >= self.slot_ticks[i] {
                self.slot_counts[i] = 0;
                self.slots[i] += 1;
                if self.slots[i] >= 5 {
                    self.stop_slot(i);
                }
            }
        }
        if self.params.linked {
            fired += self.tick_linked(counter, burst_gap);
        } else if self.params.interval > 0 {
            self.wait -= 1;
            if self.wait <= 0 {
                if self.fire() {
                    fired += 1;
                }
                let jitter_span = self.params.interval * 400 / 1000;
                self.wait = if jitter_span > 0 {
                    (self.params.interval + (self.rand(jitter_span * 2 + 1) - jitter_span)).max(1)
                } else {
                    self.params.interval.max(1)
                };
            }
        } else if !self.once_fired {
            self.once_fired = true;
            if self.fire() {
                fired += 1;
            }
        }
        fired
    }

    fn tick_linked(&mut self, counter: Option<&FrameCounterSnapshot>, burst_gap: i32) -> i32 {
        let Some(counter) = counter else {
            return 0;
        };
        if counter.generation != self.link_gen {
            self.link_gen = counter.generation;
            let level = self.link_level_pending(counter);
            self.link_level = level;
            let max_level = 20;
            let t = if max_level > 1 {
                (level - 1.0) / (max_level - 1) as f32
            } else {
                0.0
            };
            self.params.max_on = (level.round() as i32).clamp(1, 20);
            // Slow/fast tick bounds are surface settings; the state
            // machine keeps the interpolation shape (slow 12 → fast 3).
            self.params.ticks = (12.0 + (3.0 - 12.0) * t).round().max(1.0) as i32;
            self.link_interval =
                (5.0 * self.params.ticks as f32 / self.params.max_on as f32).max(1.0);
            if counter.delta_a <= 0.0 {
                self.due = 0.0;
                self.link_planned = 0;
            } else if counter.ticks <= 0 {
                self.due = self.params.max_on as f32;
            } else {
                self.due = (self.due + 1.0).min(self.params.max_on as f32);
            }
            if counter.delta_a > 0.0 {
                self.link_planned = if counter.ticks <= 0 {
                    self.params.max_on
                } else {
                    (1 + (counter.ticks as f32 / self.link_interval).floor() as i32).max(1)
                };
                self.link_fired = 0;
            }
        }
        if counter.stepped
            && !counter.counting
            && self.due < 1.0
            && self.link_fired < self.link_planned
        {
            self.link_fired = self.link_planned;
        }
        if counter.counting && counter.delta_a > 0.0 {
            self.due = (self.due + 1.0 / self.link_interval).min(self.params.max_on as f32);
        }
        if self.cool > 0 {
            self.cool -= 1;
        }
        let mut fired = 0;
        if self.due >= 1.0 && self.cool <= 0 && self.fire() {
            self.due -= 1.0;
            let jitter = (self.link_interval * 1.5).round() as i32 + 1;
            self.cool = burst_gap.max(1).max(self.rand(jitter));
            if counter.stepped && self.link_planned > 0 {
                self.link_fired += 1;
            }
            fired += 1;
        }
        fired
    }

    fn link_level_pending(&self, counter: &FrameCounterSnapshot) -> f32 {
        // The surface supplies its link thresholds; the estate
        // default mirrors the recorded curve's shape.
        spurt_level(counter.delta_a.abs(), 40, 4000, 20)
    }

    /// `"{on}/{max}@{level}"` while active, `"-"` while not.
    pub fn summary(&self) -> String {
        if !self.active {
            return "-".to_string();
        }
        let on = self.slots.iter().filter(|&&f| f >= 0).count();
        format!("{on}/{}@{:.1}", self.params.max_on, self.link_level)
    }
}

/// One frame-cell surface's live-refresh inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameCellSurface {
    pub phone_mode: bool,
    pub phone_present: bool,
    pub slit_active: bool,
    pub phone_uv_captured: bool,
    pub wipe_active: bool,
    pub wipe_row_index: i32,
    pub actual_index: i32,
}

/// What the live refresh decided to do, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameCellAction {
    RestorePhoneUvDefault,
    ApplyPhoneCell,
    ClearWipeCell,
    ApplyWipeCell(i32),
    ApplyWipeCounter(i32),
    ApplyWipeSpurt(i32),
    ApplyPhoneCounter(i32),
    ApplyPhoneSpurt(i32),
}

/// The live frame-cell refresh routing: when the phone cell cannot
/// be applied (and no slit is showing) the captured default UV is
/// restored; the wipe row — when active — gets its cell, counter,
/// and spurt; the phone — in phone mode — gets its counter and
/// spurt for the actual index.
pub fn refresh_frame_cell_live(
    surface: &FrameCellSurface,
    phone_cell_applies: bool,
) -> Vec<FrameCellAction> {
    let mut out = Vec::new();
    if surface.phone_mode
        && surface.phone_present
        && !phone_cell_applies
        && !surface.slit_active
        && surface.phone_uv_captured
    {
        out.push(FrameCellAction::RestorePhoneUvDefault);
    }
    if surface.phone_mode && surface.phone_present && phone_cell_applies {
        out.push(FrameCellAction::ApplyPhoneCell);
    }
    if surface.wipe_active && surface.wipe_row_index >= 0 {
        out.push(FrameCellAction::ApplyWipeCell(surface.wipe_row_index));
        out.push(FrameCellAction::ApplyWipeCounter(surface.wipe_row_index));
        out.push(FrameCellAction::ApplyWipeSpurt(surface.wipe_row_index));
    }
    if surface.phone_mode && surface.phone_present {
        out.push(FrameCellAction::ApplyPhoneCounter(surface.actual_index));
        out.push(FrameCellAction::ApplyPhoneSpurt(surface.actual_index));
    }
    out
}

// ---------------------------------------------------------------------------
// ReplayFiles — stage/slot surface, header model, best-slot policy.
// (The persisted .detreplay.gz byte format itself is not adapted;
// see the ledger. What follows is the in-memory model and policy.)
// ---------------------------------------------------------------------------

pub const REPLAY_VERSION: i32 = 34;
pub const MIN_REPLAY_VERSION: i32 = 34;
pub const REPLAY_KEEP: usize = 5;
pub const REPLAY_KEEP_SHARED: usize = 10;
pub const MUSHOKU_STAGE: i32 = 20;
pub const VIEWER_STAGES: [i32; 5] = [1, 2, 3, 4, 20];
pub const SLOT_BEST: &str = "B";
pub const SLOT_TIME: &str = "T";
pub const SLOT_ACME: &str = "A";

/// A replay file's header, as an estate-owned record. Defaults
/// match the original's field initialisers.
#[derive(Clone, Debug, PartialEq)]
pub struct ReplayInfo {
    pub path: String,
    pub build: Option<String>,
    pub replay_ver: i32,
    pub bgm_floor_reset: bool,
    pub stage: i32,
    pub recorded_at: Option<String>,
    pub frames: i32,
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
    pub tier: i32,
    pub loop_count: i32,
    pub id: String,
    pub data: String,
    pub migrated_from: String,
    pub dev_knobs: String,
    pub shared: bool,
    pub borrow: bool,
    pub seek_floor: i32,
    pub seek_boss: bool,
}

impl Default for ReplayInfo {
    fn default() -> Self {
        ReplayInfo {
            path: String::new(),
            build: None,
            replay_ver: 0,
            bgm_floor_reset: true,
            stage: 20,
            recorded_at: None,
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
            tier: 1,
            loop_count: -1,
            id: String::new(),
            data: String::new(),
            migrated_from: String::new(),
            dev_knobs: String::new(),
            shared: false,
            borrow: false,
            seek_floor: -1,
            seek_boss: true,
        }
    }
}

impl ReplayInfo {
    /// The time-attack frame count when present, else the raw
    /// frame count.
    pub fn time_frames(&self) -> i32 {
        if self.ta_frames < 0 {
            self.frames
        } else {
            self.ta_frames
        }
    }
}

/// A finished run's result, carried into the best-slot policy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunResult {
    pub frames: i32,
    pub ta_frames: i32,
    pub cleared: bool,
    pub score: i32,
    pub score_exp: i32,
    pub acme_max: i32,
    pub acme_max_exp: i32,
}

/// The viewer-stage menu function name for a stage
/// (`リプレイ禁書庫` + zero-padded stage).
pub fn viewer_stage_func(stage: i32) -> String {
    format!("リプレイ禁書庫{stage:02}")
}

/// Parse a viewer-stage menu function name back to its stage;
/// `-1` when the name is not a viewer-stage function.
pub fn parse_viewer_stage_func(func: &str) -> i32 {
    let Some(rest) = func.strip_prefix("リプレイ禁書庫") else {
        return -1;
    };
    rest.parse().unwrap_or(-1)
}

/// The rotation prefix for a stage's replay files.
pub fn rotate_prefix(stage: i32) -> String {
    if stage != MUSHOKU_STAGE {
        format!("s{stage:02}_")
    } else {
        "mushoku_".to_string()
    }
}

/// The best slots a stage keeps: stage 20 keeps the single best;
/// other stages keep best-time and best-acme.
pub fn best_slots(stage: i32) -> &'static [&'static str] {
    if stage != MUSHOKU_STAGE {
        &[SLOT_TIME, SLOT_ACME]
    } else {
        &[SLOT_BEST]
    }
}

/// The best file name for a stage/slot, when the slot exists there.
pub fn best_file(stage: i32, slot: &str) -> Option<String> {
    if stage == MUSHOKU_STAGE {
        if slot == SLOT_BEST {
            return Some("best_mushoku.detreplay.gz".to_string());
        }
        return None;
    }
    match slot {
        SLOT_TIME => Some(format!("best_s{stage:02}_time.detreplay.gz")),
        SLOT_ACME => Some(format!("best_s{stage:02}_acme.detreplay.gz")),
        _ => None,
    }
}

/// Only the current replay version is playable.
pub fn is_playable_ver(replay_ver: i32) -> bool {
    replay_ver >= MIN_REPLAY_VERSION && replay_ver <= REPLAY_VERSION
}

pub fn is_playable(info: &ReplayInfo) -> bool {
    is_playable_ver(info.replay_ver)
}

/// Body lines of a replay text: non-empty lines that are not
/// `#` headers.
pub fn body_lines(text: &str) -> Vec<&str> {
    text.split('\n')
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

/// The body id: the first 8 bytes of the SHA-256 of the body lines
/// (each suffixed with `\n`), lowercase hex.
pub fn body_id(lines: &[&str]) -> String {
    let mut text = String::new();
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    let hex = crate::save::sha256_hex(text.as_bytes());
    hex[..16].to_string()
}

/// Lexicographic (level, exp) comparison: 1 / -1 / 0.
pub fn compare_score(a_lv: i32, a_exp: i32, b_lv: i32, b_exp: i32) -> i32 {
    if a_lv != b_lv {
        return if a_lv > b_lv { 1 } else { -1 };
    }
    if a_exp != b_exp {
        return if a_exp > b_exp { 1 } else { -1 };
    }
    0
}

/// Which best slots a finished run replaces, given the current
/// holders. Stage 20 competes on score alone; other stages compete
/// on clear time (slot T, cleared runs only) and acme (slot A).
pub fn best_updates(
    stage: i32,
    result: &RunResult,
    current: &dyn Fn(&str) -> Option<ReplayInfo>,
) -> Vec<&'static str> {
    let mut out = Vec::new();
    if stage == MUSHOKU_STAGE {
        let cur = current(SLOT_BEST);
        if result.score >= 0
            && (cur.is_none()
                || compare_score(
                    result.score,
                    result.score_exp,
                    cur.as_ref().unwrap().score,
                    cur.as_ref().unwrap().score_exp,
                ) > 0)
        {
            out.push(SLOT_BEST);
        }
        return out;
    }
    let cur_t = current(SLOT_TIME);
    if result.cleared
        && result.ta_frames > 0
        && (cur_t.is_none() || result.ta_frames < cur_t.as_ref().unwrap().time_frames())
    {
        out.push(SLOT_TIME);
    }
    let cur_a = current(SLOT_ACME);
    if result.acme_max >= 0
        && (cur_a.is_none()
            || compare_score(
                result.acme_max,
                result.acme_max_exp,
                cur_a.as_ref().unwrap().acme_max,
                cur_a.as_ref().unwrap().acme_max_exp,
            ) > 0)
    {
        out.push(SLOT_ACME);
    }
    out
}

/// Prune policy: from `(name, mtime)` pairs, the names beyond the
/// newest `keep`, in deletion order (oldest-kept first).
pub fn prune_candidates(mut files: Vec<(&str, i64)>, keep: usize) -> Vec<&str> {
    files.sort_by_key(|&(_, mtime)| std::cmp::Reverse(mtime));
    files.into_iter().skip(keep).map(|(name, _)| name).collect()
}

/// Resolve a slot selector against a stage's list and bests:
/// `B`/`T`/`A` name bests; a 1-based number names a list entry.
pub fn for_slot<'a>(
    stage: i32,
    slot: &str,
    list: &'a [ReplayInfo],
    best: &dyn Fn(i32, &str) -> Option<&'a ReplayInfo>,
) -> Option<&'a ReplayInfo> {
    match slot {
        SLOT_BEST | SLOT_TIME | SLOT_ACME => best(stage, slot),
        _ => {
            let n: i32 = slot.parse().ok()?;
            if n < 1 || n as usize > list.len() {
                None
            } else {
                Some(&list[(n - 1) as usize])
            }
        }
    }
}

/// Find a shared replay by id, or by its `<id>.detreplay.gz` name.
pub fn shared_for_id<'a>(shared: &'a [ReplayInfo], id: &str) -> Option<&'a ReplayInfo> {
    if id.is_empty() {
        return None;
    }
    shared.iter().find(|info| {
        info.id == id
            || info
                .path
                .rsplit('/')
                .next()
                .map(|name| name == format!("{id}.detreplay.gz"))
                .unwrap_or(false)
    })
}

/// Parse a replay text's `#key=value` header block (lines are read
/// only while they start with `#`) into a [`ReplayInfo`].
pub fn parse_replay_header(text: &str, path: &str, shared: bool) -> ReplayInfo {
    let mut info = ReplayInfo {
        path: path.to_string(),
        shared,
        ..Default::default()
    };
    for line in text.split('\n') {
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
            "build" => info.build = Some(value.to_string()),
            "replay_ver" => info.replay_ver = value.parse().unwrap_or(0),
            "bgm_floor_reset" => info.bgm_floor_reset = value != "0",
            "stage" => {
                if let Ok(v) = value.parse::<i32>() {
                    if v > 0 {
                        info.stage = v;
                    }
                }
            }
            "recorded_at" => info.recorded_at = Some(value.to_string()),
            "frames" => info.frames = value.parse().unwrap_or(0),
            "ta_frames" => info.ta_frames = value.parse().unwrap_or(0),
            "floor" => info.floor = value.parse().unwrap_or(0),
            "cleared" => info.cleared = value == "1",
            "fuck" => info.fuck = value.parse().unwrap_or(0),
            "score" => info.score = value.parse().unwrap_or(0),
            "score_exp" => info.score_exp = value.parse().unwrap_or(0),
            "acme_max" => info.acme_max = value.parse().unwrap_or(0),
            "acme_max_exp" => info.acme_max_exp = value.parse().unwrap_or(0),
            "seed" => info.seed = value.parse().unwrap_or(0),
            "reset_seed" => info.reset_seed = value.parse().unwrap_or(0),
            "clear_rank" => info.clear_rank = value.parse().unwrap_or(0),
            "inmon_lv" => info.inmon_lv = value.parse().unwrap_or(0),
            "hands" => {
                info.hands = if value.is_empty() {
                    Vec::new()
                } else {
                    value.split(',').map(|s| s.to_string()).collect()
                }
            }
            "zetcho" => info.zetcho = value.to_string(),
            "premium" => info.premium = value.parse().unwrap_or(0),
            "loop" => info.loop_count = value.parse().unwrap_or(-1),
            "tier" => {
                info.tier = match value.parse::<i32>() {
                    Ok(v) if v >= 1 => v,
                    _ => 1,
                }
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

// ---------------------------------------------------------------------------
// ReplayCompat — row keys, key mapping, menu/resummon/roll compatibility.
// ---------------------------------------------------------------------------

pub const ROW_KEY_REV: i32 = 13;
pub const SEIHEKI_KEY_REV: i32 = 12;
pub const RESUMMON_POPCUR_REV: i32 = 18;

fn col(row: &[String], c: i32) -> &str {
    if c < 0 {
        return "";
    }
    row.get(c as usize).map(|s| s.as_str()).unwrap_or("")
}

/// The aux value: a non-negative aux reads its column; a negative
/// aux reads column `-aux` and keeps a leading `[...]` bracket
/// prefix (through the first `]`), else empty.
fn aux_value(row: &[String], aux: i32) -> String {
    if aux >= 0 {
        return col(row, aux).to_string();
    }
    let text = col(row, -aux);
    if !text.starts_with('[') {
        return String::new();
    }
    match text.find(']') {
        Some(idx) if idx > 1 => text[..=idx].to_string(),
        _ => String::new(),
    }
}

/// The legacy (pre-rev-13) row key: the id column, displaced by the
/// form column for the ranking screen, and — at sim rev >= 12 — by
/// a form that itself starts with the selection label.
pub fn legacy_row_key(row: &[String], sim_rev: i32) -> String {
    let mut key = col(row, 0).to_string();
    let form = col(row, 9);
    if form == "性癖ランキング" {
        key = "性癖ランキング".to_string();
    }
    if key == "性癖選択" && sim_rev >= SEIHEKI_KEY_REV && form.starts_with("性癖選択") {
        key = form.to_string();
    }
    if key.is_empty() {
        key = form.to_string();
    }
    key
}

/// Compute every row's key, with duplicate disambiguation: rows
/// sharing an id are keyed by form; rows still colliding are
/// suffixed with the first aux column (form, story, then the
/// bracket prefix of the message column) whose values are all
/// non-empty and distinct. Returns the keys and the count of rows
/// left in unresolved duplicate groups.
pub fn ensure_row_keys(rows: &[Vec<String>]) -> (Vec<String>, usize) {
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, row) in rows.iter().enumerate() {
        let id = col(row, 0);
        if !id.is_empty() {
            groups.entry(id.to_string()).or_default().push(i);
        }
    }
    let mut keys: Vec<String> = vec![String::new(); rows.len()];
    for (j, row) in rows.iter().enumerate() {
        let id = col(row, 0);
        let form = col(row, 9);
        if id.is_empty() {
            keys[j] = form.to_string();
        } else if groups[id].len() == 1 || form.is_empty() {
            keys[j] = id.to_string();
        } else {
            keys[j] = form.to_string();
        }
    }
    let mut dup_count = 0usize;
    for members in groups.values() {
        if members.len() < 2 {
            continue;
        }
        // Regroup by the key chosen above.
        let mut by_key: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for &m in members {
            by_key.entry(keys[m].clone()).or_default().push(m);
        }
        for (key, colliding) in by_key {
            if colliding.len() < 2 {
                continue;
            }
            let mut resolved = false;
            if !col(&rows[colliding[0]], 9).is_empty() {
                for aux in [10, 8, -2] {
                    let mut seen: HashSet<String> = HashSet::new();
                    let mut ok = true;
                    for &m in &colliding {
                        let v = aux_value(&rows[m], aux);
                        if v.is_empty() || !seen.insert(v) {
                            ok = false;
                            break;
                        }
                    }
                    if ok {
                        for &m in &colliding {
                            keys[m] = format!("{}#{}", key, aux_value(&rows[m], aux));
                        }
                        resolved = true;
                        break;
                    }
                }
            }
            if !resolved {
                dup_count += colliding.len();
            }
        }
    }
    (keys, dup_count)
}

/// A row's key under the current or legacy scheme.
pub fn row_key(rows: &[Vec<String>], row: usize, legacy: bool, sim_rev: i32) -> String {
    if row >= rows.len() {
        return String::new();
    }
    if legacy {
        return legacy_row_key(&rows[row], sim_rev);
    }
    ensure_row_keys(rows).0[row].clone()
}

/// Map a recorded key forward through the per-version alias
/// tables, from the file's version up to the current one. The
/// aliasable part is the key up to the first `@`; any `@` suffix
/// is carried untouched.
pub fn map_key(
    aliases: &BTreeMap<i32, BTreeMap<String, String>>,
    file_replay_ver: i32,
    key: &str,
) -> String {
    if key.is_empty() {
        return key.to_string();
    }
    let mut key = key.to_string();
    for ver in file_replay_ver..=REPLAY_VERSION {
        if let Some(table) = aliases.get(&ver) {
            let (head, suffix) = match key.find('@') {
                Some(at) => (key[..at].to_string(), key[at..].to_string()),
                None => (key.clone(), String::new()),
            };
            if let Some(mapped) = table.get(&head) {
                key = format!("{mapped}{suffix}");
            }
        }
    }
    key
}

/// Whether the current menu context counts as a row-confirm:
/// false on the setup/save/title/side-talk/ADV targets, while a
/// level-up window is up, in library mode 1, or while a sleep-key
/// result shows.
pub fn is_row_confirm(
    menu_target: &str,
    lvup_view_or_wait: bool,
    library_mode: i32,
    sleep_key_result_showing: bool,
) -> bool {
    if matches!(
        menu_target,
        "初回セットアップ" | "セーブデータ選択" | "タイトル" | "横会話" | "ＡＤＶ"
    ) {
        return false;
    }
    if lvup_view_or_wait || library_mode == 1 || sleep_key_result_showing {
        return false;
    }
    true
}

/// A parsed recorded pick: `menu|key|occurrence`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedPick {
    pub menu: String,
    pub key: String,
    pub occurrence: i32,
}

pub fn parse_pick(pick: &str) -> Option<RecordedPick> {
    let parts: Vec<&str> = pick.split('|').collect();
    if parts.len() < 3 {
        return None;
    }
    Some(RecordedPick {
        menu: parts[0].to_string(),
        key: parts[1].to_string(),
        occurrence: parts[2].parse().ok()?,
    })
}

/// What applying a recorded pick decides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickOutcome {
    Ignored,
    MenuMismatch,
    AlreadyThere,
    /// Same key, different occurrence, on a resummon menu: the row
    /// is kept (the recorded occurrence cannot be honoured).
    RowKeep,
    Remapped(i32),
    Missing,
}

/// The current menu state a recorded pick is applied against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickContext {
    pub current_menu: String,
    pub current_key: String,
    pub current_occurrence: i32,
    /// Whether the current menu is a synth-list menu (the resummon
    /// fix attempts run there before the slot search).
    pub is_synth_menu: bool,
    pub resummon_pending_nonempty: bool,
}

/// The pick-application decision, over host-supplied current state
/// and slot lookup. `find_slot(key, occurrence)` is the host's menu
/// search; the resummon fix attempts run before it on synth menus.
pub fn apply_pick(
    pick: &str,
    source_ver: i32,
    aliases: &BTreeMap<i32, BTreeMap<String, String>>,
    ctx: &PickContext,
    find_slot: &dyn Fn(&str, i32) -> Option<i32>,
) -> PickOutcome {
    let Some(parsed) = parse_pick(pick) else {
        return PickOutcome::Ignored;
    };
    if parsed.menu != ctx.current_menu {
        return PickOutcome::MenuMismatch;
    }
    let key = map_key(aliases, source_ver, &parsed.key);
    if ctx.current_key == key && ctx.current_occurrence == parsed.occurrence {
        return PickOutcome::AlreadyThere;
    }
    if (ctx.current_menu == "探索再召喚" || ctx.current_menu == "探索編成")
        && ctx.resummon_pending_nonempty
        && ctx.current_key == key
    {
        return PickOutcome::RowKeep;
    }
    match find_slot(&key, parsed.occurrence) {
        Some(slot) => PickOutcome::Remapped(slot),
        None => PickOutcome::Missing,
    }
}

/// The resummon compatibility state: an armed candidate list and
/// the pending (new uid, candidates) fixes.
#[derive(Clone, Debug, Default)]
pub struct ResummonState {
    armed: Option<Vec<String>>,
    pub pending: Vec<(String, Vec<String>)>,
}

/// The field operations the resummon fix needs from the host.
pub trait ResummonField {
    fn hand_skill(&self, uid: &str) -> String;
    fn replace_hand_kind(&mut self, uid: &str, key: &str) -> String;
    fn cursor_synth_uid(&self) -> String;
}

impl ResummonState {
    /// Arm the candidate list (recorded candidates plus the
    /// target's current skill name as the last entry).
    pub fn arm(&mut self, candidates: Vec<String>, target_skill: String) {
        let mut cands = candidates;
        cands.push(target_skill);
        self.armed = Some(cands);
    }

    /// A resummon finished: queue the fix when a candidate list was
    /// armed and the new uid is non-empty.
    pub fn finish(&mut self, new_uid: &str) {
        if let Some(cands) = self.armed.take() {
            if !new_uid.is_empty() {
                self.pending.push((new_uid.to_string(), cands));
            }
        }
    }

    /// Try the pick-side fix: the newest pending entry whose
    /// candidates contain `key`, whose current skill differs from
    /// `key`, is rewritten to `key`; its pending uid follows the
    /// replacement.
    pub fn try_fix_pick(&mut self, key: &str, field: &mut dyn ResummonField) -> bool {
        for i in (0..self.pending.len()).rev() {
            let (uid, cands) = self.pending[i].clone();
            if !cands.iter().any(|c| c == key) {
                continue;
            }
            let current = field.hand_skill(&uid);
            if current.is_empty() || current == key {
                return false;
            }
            let new_uid = field.replace_hand_kind(&uid, key);
            if new_uid.is_empty() {
                return false;
            }
            self.pending[i].0 = new_uid;
            return true;
        }
        false
    }

    /// Try the cursor-row fix: the newest pending entry for the
    /// cursor's synth uid, when `key` is among its candidates and
    /// is not already the row's skill.
    pub fn try_fix_at_cursor_row(&mut self, key: &str, field: &mut dyn ResummonField) -> bool {
        let cursor_uid = field.cursor_synth_uid();
        if cursor_uid.is_empty() {
            return false;
        }
        for i in (0..self.pending.len()).rev() {
            let (uid, cands) = self.pending[i].clone();
            if uid != cursor_uid {
                continue;
            }
            if !cands.iter().any(|c| c == key) {
                return false;
            }
            let current = field.hand_skill(&uid);
            if current.is_empty() || current == key {
                return false;
            }
            let new_uid = field.replace_hand_kind(&uid, key);
            if new_uid.is_empty() {
                return false;
            }
            self.pending[i].0 = new_uid;
            return true;
        }
        false
    }

    pub fn clear_pending(&mut self) {
        self.pending.clear();
    }
}

/// Multiset equality of two member lists.
pub fn same_members(a: &[String], b: &[String]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut a: Vec<&String> = a.iter().collect();
    let mut b: Vec<&String> = b.iter().collect();
    a.sort();
    b.sort();
    a == b
}

/// The result of matching a recorded roll against the live one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RollMatch {
    /// No recorded roll remained.
    Extra,
    /// Same members; `same_order` distinguishes identical order.
    Ok { same_order: bool },
    /// Mismatch; the recorded lineup may be overwritten in when the
    /// mode matches.
    Mismatch { mode_matches: bool },
}

/// Match a recorded roll line (`mode|member,member:qual,...`)
/// against the live lineup. Members are key-mapped (the part before
/// any `:`), then compared as multisets.
pub fn match_roll(
    mode: &str,
    recorded: &str,
    now: &[String],
    source_ver: i32,
    aliases: &BTreeMap<i32, BTreeMap<String, String>>,
) -> RollMatch {
    let (rec_mode, members) = match recorded.find('|') {
        Some(at) => (&recorded[..at], &recorded[at + 1..]),
        None => (recorded, ""),
    };
    let mapped: Vec<String> = if members.is_empty() {
        Vec::new()
    } else {
        members
            .split(',')
            .map(|m| match m.find(':') {
                Some(at) => format!("{}{}", map_key(aliases, source_ver, &m[..at]), &m[at..]),
                None => map_key(aliases, source_ver, m),
            })
            .collect()
    };
    if rec_mode == mode && same_members(&mapped, now) {
        RollMatch::Ok {
            same_order: mapped.iter().map(|s| s.as_str()).collect::<Vec<_>>()
                == now.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
        }
    } else {
        RollMatch::Mismatch {
            mode_matches: rec_mode == mode,
        }
    }
}

// ---------------------------------------------------------------------------
// ReplayStartState — typed snapshot session.
// (The BinaryFormatter/GZip/Base64 text form is a named exclusion;
// this is the estate-owned typed analogue: capture/apply/restore
// over structured snapshots, with the viewer-state save/restore
// discipline intact.)
// ---------------------------------------------------------------------------

/// The player-state fields a start-state blob carries.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerState {
    pub clabo_id: String,
    pub tutorial_pause_on: i32,
    pub inmon_lv: i32,
}

/// A start-state snapshot: a data version, the player state, and
/// the eleven named data sections, each an ordered string list.
#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotBlob {
    pub data_version: i32,
    pub player: PlayerState,
    pub sections: BTreeMap<String, Vec<String>>,
}

pub const SNAPSHOT_SECTIONS: [&str; 11] = [
    "skill",
    "gacya",
    "dungeon",
    "story",
    "memories",
    "pass",
    "sexroom",
    "fadv",
    "yokukaiwa",
    "kinstock",
    "pla",
];

/// Replace a destination section's contents with the source's.
pub fn copy_into(dst: &mut Vec<String>, src: &[String]) {
    dst.clear();
    dst.extend(src.iter().cloned());
}

/// The viewer-environment fields preserved across a start-state
/// apply (settings and survey/share state the replay must not
/// clobber).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewerEnv {
    pub sound: i32,
    pub full_screen: i32,
    pub lightweight_mode: i32,
    pub volume_bgm: i32,
    pub volume_se: i32,
    pub volume_voice: i32,
    pub speed_text: i32,
    pub wait_text: i32,
    pub language_id: i32,
    pub song_lang_local: i32,
    pub nsfw_frag: i32,
    pub cum_view_rate: i32,
    pub debug_log_send: i32,
    pub first_dialog_done: i32,
    pub beginner_mode_on: i32,
    pub total_play_seconds: f32,
    pub current_version_play_seconds: f32,
    pub last_seen_version: String,
    pub last_surveyed_version: String,
    pub clabo_id: String,
    pub survey_postpone_day: String,
    pub survey_answer_count: i32,
    pub survey_postpone_count: i32,
    pub survey_reward_unlocked: i32,
    pub replay_share_upload: i32,
    pub replay_rank_upload: i32,
    pub nickname: String,
    pub fx_particle: i32,
}

/// The run-scoped accumulators preserved across a viewer session.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunAccum {
    pub h_tama_get_count: i32,
    pub get_h_tama: i32,
    pub get_mark_gold: i32,
    pub get_keys: i32,
    pub h_nuno_get_count: Option<Vec<i32>>,
    pub get_h_nuno: Option<Vec<i32>>,
    pub run_tier_clear_mask: i32,
    pub run_chaos_boss_mask: i32,
    pub run_first_orb: i32,
}

impl RunAccum {
    /// Write back into a live accumulator: array fields are only
    /// overwritten when the snapshot carries them.
    pub fn write_into(&self, dst: &mut RunAccum) {
        dst.h_tama_get_count = self.h_tama_get_count;
        dst.get_h_tama = self.get_h_tama;
        dst.get_mark_gold = self.get_mark_gold;
        dst.get_keys = self.get_keys;
        if let Some(v) = &self.h_nuno_get_count {
            dst.h_nuno_get_count = Some(v.clone());
        }
        if let Some(v) = &self.get_h_nuno {
            dst.get_h_nuno = Some(v.clone());
        }
        dst.run_tier_clear_mask = self.run_tier_clear_mask;
        dst.run_chaos_boss_mask = self.run_chaos_boss_mask;
        dst.run_first_orb = self.run_first_orb;
    }

    pub fn tama_total(&self) -> i32 {
        self.h_tama_get_count + self.get_h_tama
    }
}

/// The host the start-state session drives: the live save.
pub trait StartStateHost {
    fn capture_blob(&self) -> SnapshotBlob;
    /// Apply a blob; when `viewer_env` is given it is written back
    /// over the applied state (the viewer's own settings win).
    fn apply_blob(&mut self, blob: &SnapshotBlob, viewer_env: Option<&ViewerEnv>);
    fn env(&self) -> ViewerEnv;
    fn run_id(&self) -> String;
    fn set_run_id(&mut self, id: &str);
    fn accum(&self) -> RunAccum;
    fn set_accum(&mut self, accum: &RunAccum);
    fn discard_day_end(&mut self, _reason: &str) {}
}

/// The start-state session: applying a snapshot saves the viewer's
/// own blob/run/accumulators first (once); restoring puts them
/// back. The world serial increments per apply and wraps to 1.
#[derive(Clone, Debug, Default)]
pub struct StartStateSession {
    active: bool,
    world_serial: i32,
    viewer_blob: Option<SnapshotBlob>,
    viewer_run: Option<String>,
    viewer_accum: RunAccum,
    apply_anchor_frame: i32,
}

impl StartStateSession {
    pub fn active(&self) -> bool {
        self.active
    }

    /// The world id: 0 while inactive, else the serial.
    pub fn world_id(&self) -> i32 {
        if self.active { self.world_serial } else { 0 }
    }

    /// Capture the host's current state as a typed snapshot.
    pub fn capture(host: &dyn StartStateHost) -> SnapshotBlob {
        host.capture_blob()
    }

    /// A share-safe copy: the clabo id is emptied.
    pub fn strip_for_share(blob: &SnapshotBlob) -> SnapshotBlob {
        let mut out = blob.clone();
        out.player.clabo_id = String::new();
        out
    }

    /// The clabo id a snapshot carries.
    pub fn peek_clabo_id(blob: &SnapshotBlob) -> &str {
        &blob.player.clabo_id
    }

    /// Apply a snapshot. The first apply of a session snapshots
    /// the viewer's own state for later restoration.
    pub fn apply(&mut self, host: &mut dyn StartStateHost, blob: &SnapshotBlob, anchor_frame: i32) {
        if !self.active {
            self.viewer_blob = Some(host.capture_blob());
            self.viewer_run = Some(host.run_id());
            self.viewer_accum = host.accum();
            self.apply_anchor_frame = anchor_frame;
        }
        let env = host.env();
        host.discard_day_end("ReplayStartState.Apply");
        self.world_serial += 1;
        if self.world_serial <= 0 {
            self.world_serial = 1;
        }
        self.active = true;
        host.apply_blob(blob, Some(&env));
    }

    fn restore(&mut self, host: &mut dyn StartStateHost, with_accum: bool) {
        if let Some(blob) = self.viewer_blob.take() {
            host.apply_blob(&blob, None);
        }
        if let Some(run) = self.viewer_run.take() {
            host.set_run_id(&run);
        }
        if with_accum {
            let mut acc = host.accum();
            self.viewer_accum.write_into(&mut acc);
            host.set_accum(&acc);
        }
        host.discard_day_end("ReplayStartState.Restore");
        self.active = false;
    }

    /// The per-tick restore: fires only at the home menu, once the
    /// run anchor has moved past the apply anchor. Accumulators are
    /// NOT restored here (that is the force path's job).
    pub fn tick_restore(
        &mut self,
        host: &mut dyn StartStateHost,
        current_menu: &str,
        last_anchor_frame: i32,
    ) -> bool {
        if !self.active || current_menu != "ホーム" || last_anchor_frame == self.apply_anchor_frame
        {
            return false;
        }
        self.restore(host, false);
        true
    }

    /// The unconditional restore: blob, run, and accumulators.
    pub fn force_restore(&mut self, host: &mut dyn StartStateHost) -> bool {
        if !self.active {
            return false;
        }
        self.restore(host, true);
        true
    }
}

// ---------------------------------------------------------------------------
// InputRecorder — the non-format lifecycle.
// (Capture/CommitFrame/PushCurrentRun/RecordRoll and every text
// serialiser are named exclusions; this is the arming, tagging,
// pending-op, suspend/resume state those exclusions sit inside.)
// ---------------------------------------------------------------------------

/// The header tags a run records at its anchor.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecordTags {
    pub run_seed: u32,
    pub reset_seed: u32,
    pub recorded_at: String,
    pub run_stage: i32,
    pub inmon_lv: i32,
    pub hands: String,
    pub zetcho: String,
    pub zetcho_owned: String,
    pub premium: i32,
    pub loop_count: i32,
    pub jailbreak: String,
    pub autoplay: bool,
    pub rank_rule: Option<String>,
    pub rank_caps: Option<String>,
    pub dev_knobs: String,
}

/// A suspended run held across a defeat watch.
#[derive(Clone, Debug, PartialEq)]
pub struct SuspendedRun {
    pub stage: i32,
    pub result: RunResult,
    pub pending_ops: Vec<String>,
}

/// What finishing a run hands back to the host (which owns any
/// persistence — the file text is a named exclusion).
#[derive(Clone, Debug, PartialEq)]
pub struct FinishOutcome {
    pub result: RunResult,
    pub migrate_failed_desync: Option<String>,
    pub migrate_source_path: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct InputRecorder {
    armed: bool,
    run_mode: bool,
    migrate_run: bool,
    migrate_desync: Option<String>,
    migrate_src_path: Option<String>,
    product_run: bool,
    paused: bool,
    pending_directive: Option<String>,
    tags: RecordTags,
    frames_total: i32,
    ta_frames: i32,
    max_floor: i32,
    fuck_count: i32,
    cleared: bool,
    boss_score: i32,
    boss_score_exp: i32,
    acme_max: i32,
    acme_max_exp: i32,
    suspended: Option<SuspendedRun>,
    mouse_ops: Vec<String>,
    mouse_ops_frame: i32,
    picks: Vec<String>,
    picks_frame: i32,
    guide_ops: Vec<String>,
    guide_ops_frame: i32,
}

impl InputRecorder {
    pub fn is_recording_run(&self) -> bool {
        self.armed && self.run_mode
    }

    pub fn is_migrating(&self) -> bool {
        self.armed && self.run_mode && self.migrate_run
    }

    pub fn run_ta_frames(&self) -> i32 {
        self.ta_frames
    }

    pub fn current_acme_max(&self) -> i32 {
        if self.is_recording_run() {
            self.acme_max
        } else {
            -1
        }
    }

    pub fn current_boss_score(&self) -> i32 {
        if self.is_recording_run() {
            self.boss_score
        } else {
            -1
        }
    }

    pub fn current_run_stage(&self) -> i32 {
        if self.is_recording_run() {
            self.tags.run_stage
        } else {
            -1
        }
    }

    pub fn has_suspended_run(&self) -> bool {
        self.suspended.is_some()
    }

    /// A playback desync is remembered only by a migrating run,
    /// and only the first one.
    pub fn on_playback_desync(&mut self, reason: &str) {
        if self.is_migrating() && self.migrate_desync.is_none() {
            self.migrate_desync = Some(if reason.is_empty() {
                "desync".to_string()
            } else {
                reason.to_string()
            });
        }
    }

    /// Arm a run recording at the run anchor.
    pub fn on_run_anchor(
        &mut self,
        tags: RecordTags,
        product: bool,
        migrate_source: Option<String>,
    ) {
        self.product_run = product;
        self.migrate_run = migrate_source.is_some();
        self.migrate_desync = None;
        self.migrate_src_path = migrate_source;
        self.tags = tags;
        self.max_floor = 0;
        self.cleared = false;
        self.fuck_count = 0;
        self.boss_score = -1;
        self.boss_score_exp = -1;
        self.acme_max = -1;
        self.acme_max_exp = -1;
        self.armed = true;
        self.run_mode = true;
        self.paused = true;
        self.pending_directive = None;
        self.frames_total = 0;
        self.ta_frames = 0;
        self.mouse_ops.clear();
        self.picks.clear();
        self.guide_ops.clear();
    }

    /// Arm a plain (non-run) recording at the battle anchor.
    pub fn on_battle_anchor(&mut self) {
        if !self.armed || !self.run_mode {
            self.armed = true;
            self.run_mode = false;
            self.paused = true;
            self.pending_directive = None;
            self.frames_total = 0;
            self.mouse_ops.clear();
            self.picks.clear();
            self.guide_ops.clear();
        }
    }

    pub fn note_rank_run(&mut self, rule_id: &str, caps: &str) {
        if self.armed && self.run_mode {
            self.tags.rank_rule = Some(rule_id.to_string());
            self.tags.rank_caps = Some(caps.to_string());
        }
    }

    /// Abort: discard any suspended run, then the live one.
    /// Returns the (frames, stage) of the aborted run, if any.
    pub fn abort_run(&mut self, _reason: &str) -> Option<(i32, i32)> {
        let _ = self.resolve_suspended(false, false);
        if !(self.armed && self.run_mode) {
            return None;
        }
        let out = (self.frames_total, self.tags.run_stage);
        self.armed = false;
        self.run_mode = false;
        self.paused = true;
        self.pending_directive = None;
        self.migrate_run = false;
        self.product_run = false;
        Some(out)
    }

    /// Suspend the live run for a defeat watch. Product runs (not
    /// migrations) keep a suspended snapshot; all runs disarm.
    pub fn suspend_for_defeat_watch(&mut self) -> bool {
        if !self.armed || !self.run_mode {
            return false;
        }
        if self.product_run && !self.migrate_run {
            let mut pending = Vec::new();
            pending.extend(self.mouse_ops.iter().cloned());
            pending.extend(self.picks.iter().cloned());
            pending.extend(self.guide_ops.iter().cloned());
            self.suspended = Some(SuspendedRun {
                stage: self.tags.run_stage,
                result: RunResult {
                    frames: self.frames_total,
                    ta_frames: self.ta_frames,
                    cleared: self.cleared,
                    score: self.boss_score,
                    score_exp: self.boss_score_exp,
                    acme_max: self.acme_max,
                    acme_max_exp: self.acme_max_exp,
                },
                pending_ops: pending,
            });
        }
        self.armed = false;
        self.run_mode = false;
        self.paused = true;
        self.pending_directive = None;
        self.migrate_run = false;
        self.product_run = false;
        true
    }

    /// Resolve a suspended run: kept runs are handed back for the
    /// host to persist; nothing resolves while a playback is active.
    pub fn resolve_suspended(&mut self, keep: bool, player_active: bool) -> Option<SuspendedRun> {
        if self.suspended.is_none() || player_active {
            return None;
        }
        let run = self.suspended.take().unwrap();
        if keep { Some(run) } else { None }
    }

    /// Record a mouse op for this frame (any armed recording).
    pub fn record_mouse_op(&mut self, frame: i32, op: &str, arg: i32) {
        if !self.armed {
            return;
        }
        if self.mouse_ops_frame != frame {
            self.mouse_ops.clear();
            self.mouse_ops_frame = frame;
        }
        self.mouse_ops.push(format!("{op} {arg}"));
    }

    /// Record a menu pick for this frame (run recordings only).
    pub fn record_pick(&mut self, frame: i32, pick: &str) {
        if !self.is_recording_run() {
            return;
        }
        if self.picks_frame != frame {
            self.picks.clear();
            self.picks_frame = frame;
        }
        self.picks.push(pick.to_string());
    }

    /// Record a guide op for this frame (run recordings only).
    pub fn record_guide_op(&mut self, frame: i32, op: &str) {
        if !self.is_recording_run() {
            return;
        }
        if self.guide_ops_frame != frame {
            self.guide_ops.clear();
            self.guide_ops_frame = frame;
        }
        self.guide_ops.push(op.to_string());
    }

    /// A directive line waits for the next committed frame.
    pub fn record_directive(&mut self, line: &str) {
        if self.is_recording_run() {
            self.pending_directive = Some(line.to_string());
        }
    }

    pub fn pending_mouse_ops(&self) -> &[String] {
        &self.mouse_ops
    }

    pub fn pending_picks(&self) -> &[String] {
        &self.picks
    }

    pub fn pending_guide_ops(&self) -> &[String] {
        &self.guide_ops
    }

    /// The run-end tick: a chaos run ending at its terminal menu
    /// finishes the recording (marking the clear menus cleared).
    pub fn tick_run_end(
        &mut self,
        chaos_run_end: bool,
        menu_target: &str,
    ) -> Option<FinishOutcome> {
        if !self.is_recording_run() || !chaos_run_end {
            return None;
        }
        if menu_target == "探索完全完了" || menu_target == "探索混完全完了" {
            self.cleared = true;
        }
        Some(self.finish_run())
    }

    /// Finish the live run (the home-menu path calls this too).
    pub fn finish_run(&mut self) -> FinishOutcome {
        let outcome = FinishOutcome {
            result: RunResult {
                frames: self.frames_total,
                ta_frames: self.ta_frames,
                cleared: self.cleared,
                score: self.boss_score,
                score_exp: self.boss_score_exp,
                acme_max: self.acme_max,
                acme_max_exp: self.acme_max_exp,
            },
            migrate_failed_desync: if self.migrate_run {
                self.migrate_desync.clone()
            } else {
                None
            },
            migrate_source_path: if self.migrate_run {
                self.migrate_src_path.clone()
            } else {
                None
            },
        };
        self.armed = false;
        self.run_mode = false;
        self.paused = true;
        self.pending_directive = None;
        self.migrate_run = false;
        self.product_run = false;
        outcome
    }

    /// Note run progress facts (the host's per-frame observations,
    /// minus the excluded frame-commit pipeline).
    pub fn note_progress(&mut self, max_floor: i32, fuck_rising_edge: bool, acme: (i32, i32)) {
        if !self.is_recording_run() {
            return;
        }
        self.max_floor = self.max_floor.max(max_floor);
        if fuck_rising_edge {
            self.fuck_count += 1;
        }
        if acme.0 > self.acme_max {
            self.acme_max = acme.0;
            self.acme_max_exp = acme.1;
        }
    }
}

// ---------------------------------------------------------------------------
// PlayLog — counters, input classification, snapshot, report assembly.
// (The persisted row format — Rows/Parse/Serialize/Flush/Load — is a
// named exclusion; counters live in memory here and the report is
// assembled over rows the host supplies.)
// ---------------------------------------------------------------------------

pub const PLAYLOG_KEEP_VERSIONS: usize = 4;
pub const PLAYLOG_LIB_COUNT: usize = 6;
pub const PLAYLOG_LIB_NAMES: [&str; 6] = ["紫", "青", "赤", "黄", "混", "無色"];
pub const INPUT_KEY: usize = 0;
pub const INPUT_MOUSE: usize = 1;
pub const INPUT_PAD: usize = 2;
pub const INPUT_TOUCH: usize = 3;

/// One version's play-log row, in memory.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayRow {
    pub ver: String,
    pub boot: i32,
    pub enter: [i32; 6],
    pub clear: [i32; 6],
    pub death: [i32; 6],
    pub max_floor: [i32; 6],
    pub input: [i32; 4],
    pub last: String,
}

/// The play-log counters for the current version.
#[derive(Clone, Debug)]
pub struct PlayLog {
    row: PlayRow,
    booted: bool,
    dirty: bool,
}

impl PlayLog {
    pub fn new(version: &str) -> Self {
        PlayLog {
            row: PlayRow {
                ver: version.to_string(),
                ..Default::default()
            },
            booted: false,
            dirty: false,
        }
    }

    fn touch(&mut self, date: &str) {
        self.row.last = date.to_string();
        self.dirty = true;
    }

    /// Boot counts once per process.
    pub fn on_boot(&mut self, date: &str) {
        if self.booted {
            return;
        }
        self.booted = true;
        self.row.boot += 1;
        self.touch(date);
    }

    fn bump(&mut self, lib: i32, date: &str, f: impl Fn(&mut PlayRow)) {
        if !(0..PLAYLOG_LIB_COUNT as i32).contains(&lib) {
            return;
        }
        f(&mut self.row);
        self.touch(date);
    }

    pub fn note_enter(&mut self, lib: i32, date: &str) {
        self.bump(lib, date, |r| r.enter[lib as usize] += 1);
    }

    pub fn note_clear(&mut self, lib: i32, date: &str) {
        self.bump(lib, date, |r| r.clear[lib as usize] += 1);
    }

    pub fn note_death(&mut self, lib: i32, date: &str) {
        self.bump(lib, date, |r| r.death[lib as usize] += 1);
    }

    pub fn note_floor(&mut self, lib: i32, floor: i32, date: &str) {
        self.bump(lib, date, |r| {
            let slot = &mut r.max_floor[lib as usize];
            if floor > *slot {
                *slot = floor;
            }
        });
    }

    pub fn current_input_counts(&self) -> String {
        format!(
            "{}/{}/{}/{}",
            self.row.input[0], self.row.input[1], self.row.input[2], self.row.input[3]
        )
    }

    pub fn current_clear(&self, lib: i32) -> i32 {
        if (0..PLAYLOG_LIB_COUNT as i32).contains(&lib) {
            self.row.clear[lib as usize]
        } else {
            0
        }
    }

    pub fn current_enter(&self, lib: i32) -> i32 {
        if (0..PLAYLOG_LIB_COUNT as i32).contains(&lib) {
            self.row.enter[lib as usize]
        } else {
            0
        }
    }

    pub fn row(&self) -> &PlayRow {
        &self.row
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }
}

/// Raw per-frame device activity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RawInput {
    pub key_any: bool,
    pub mouse_any: bool,
    pub pad_button: bool,
    pub pad_stick_active: bool,
    pub touch: bool,
}

/// Classifies raw input into the four device classes; the pad
/// stick counts only on its rising edge (held stick = one press).
#[derive(Clone, Debug, Default)]
pub struct InputClassifier {
    pad_stick_prev: bool,
}

impl InputClassifier {
    /// Returns [key, mouse, pad, touch] activity for this frame.
    pub fn classify(&mut self, raw: RawInput) -> [bool; 4] {
        let pad = raw.pad_button || (raw.pad_stick_active && !self.pad_stick_prev);
        self.pad_stick_prev = raw.pad_stick_active;
        [raw.key_any, raw.mouse_any, pad, raw.touch]
    }
}

/// Add one classified frame to a row's input counters.
pub fn note_input(row: &mut PlayRow, activity: [bool; 4]) {
    if activity.iter().any(|&a| a) {
        for i in 0..4 {
            if activity[i] {
                row.input[i] += 1;
            }
        }
    }
}

/// Stage → library index; -1 for stages with no library.
pub fn lib_from_stage(stage: i32) -> i32 {
    match stage {
        1 => 0,
        2 => 1,
        3 => 2,
        4 => 3,
        5 | 7 => 4,
        20 => 5,
        _ => -1,
    }
}

/// The current library, from the save's floor encoding
/// (`floor / 100` names the stage).
pub fn current_lib(floor: f32) -> i32 {
    lib_from_stage((floor / 100.0) as i32)
}

/// Count entries at or above `min`.
pub fn count_at_least(values: &[i32], min: i32) -> usize {
    values.iter().filter(|&&v| v >= min).count()
}

/// The facts the play-log snapshot line is built from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlaySnapshot {
    pub loop_counter: i32,
    pub loop_day: i32,
    pub loop_time: i32,
    pub inmon_lv: i32,
    pub acme_lv: i32,
    pub acme_count_total: i32,
    pub study_power: [i32; 6],
    pub deck_hands: i32,
    pub use_hands: i32,
    pub use_hands_max: i32,
    pub magic_key: i32,
    pub h_tama_get_count: i32,
    pub drink_count_total: i32,
    pub chaos_direct_count: i32,
    pub kinshoko_mix_clear: i32,
    pub chaos_stage_cleared: i32,
    pub mode_haitenai: i32,
    pub zetcho_revealed_by_century: [i32; 5],
    pub yoko_counts: [usize; 3],
    pub fadv_at_least_1: usize,
    pub fadv_total: usize,
    pub story_counts: [usize; 2],
    pub language_id: i32,
    pub total_play_seconds: i32,
    pub survey_answer_count: i32,
    pub guide_seen: String,
}

/// The snapshot line (field order and separators as recorded).
pub fn play_snapshot(s: &PlaySnapshot) -> String {
    let study = s
        .study_power
        .iter()
        .map(|v| v.to_string())
        .collect::<Vec<_>>()
        .join("/");
    let zlink = s
        .zetcho_revealed_by_century
        .iter()
        .map(|v| v.to_string())
        .collect::<Vec<_>>()
        .join("/");
    format!(
        "loop={};day={}/{};inmon={};acme={}/{};study={};hands={}/{}/{};key={};tama={};drink={};cdirect={};mix={};noise={};haiten={};zlink={};yoko={}/{}/{};fadv={}/{};story={}/{};lang={};total={};ans={};guide={}",
        s.loop_counter,
        s.loop_day,
        s.loop_time,
        s.inmon_lv,
        s.acme_lv,
        s.acme_count_total,
        study,
        s.deck_hands,
        s.use_hands,
        s.use_hands_max,
        s.magic_key,
        s.h_tama_get_count,
        s.drink_count_total,
        s.chaos_direct_count,
        s.kinshoko_mix_clear,
        s.chaos_stage_cleared,
        s.mode_haitenai,
        zlink,
        s.yoko_counts[0],
        s.yoko_counts[1],
        s.yoko_counts[2],
        s.fadv_at_least_1,
        s.fadv_total,
        s.story_counts[0],
        s.story_counts[1],
        s.language_id,
        s.total_play_seconds,
        s.survey_answer_count,
        s.guide_seen,
    )
}

/// Assemble the play-log report over host-supplied version rows.
pub fn build_report(rows: &[String], snapshot: &str) -> String {
    let mut out = String::new();
    out.push_str("# Magi-Iki play log\n");
    out.push_str("# cols: v=version t=playSec boot=launches kN=lib(enter/clear/death/maxFloor) in=presses(key/mouse/pad/touch) last=lastPlayed\n");
    out.push_str("# lib:");
    for (i, name) in PLAYLOG_LIB_NAMES.iter().enumerate() {
        out.push_str(&format!(" {i}={name}"));
    }
    out.push('\n');
    out.push_str("\n[versions]\n");
    for row in rows {
        out.push_str(row);
        out.push('\n');
    }
    out.push_str("\n[snapshot]\n");
    out.push_str(snapshot);
    out.push('\n');
    out
}

// ---------------------------------------------------------------------------
// RunTrace — session lifecycle and registration.
// (Emit and WriteLine — the trace line format and its FNV-1a
// entity-set checksum — are named exclusions.)
// ---------------------------------------------------------------------------

pub const TRACE_FRAMES: i32 = 70_000;
pub const TRACE_MAX_SEQ: usize = 200;

/// Extra pool fields recorded for a pool type, by type name.
pub fn pool_extra_fields(type_name: &str) -> &'static [&'static str] {
    match type_name {
        "Hands" => &[
            "hands_state",
            "cool_time",
            "cool_time_max",
            "deck_use",
            "fire_fail_count",
        ],
        _ => &[],
    }
}

/// A registered trace target: a name and its field names, sorted
/// ordinal (the original sorts the reflected fields the same way).
#[derive(Clone, Debug, PartialEq)]
pub struct TraceTarget {
    pub name: String,
    pub fields: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct TraceSession {
    active: bool,
    anchor_frame: i32,
    targets: Vec<TraceTarget>,
    set_targets: Vec<String>,
    pool_types: Vec<String>,
    notes: BTreeMap<String, String>,
    note_order: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraceTick {
    Inactive,
    Active,
    Closed,
}

impl TraceSession {
    /// Arm the trace: only in deterministic mode with an active
    /// autoplay input. Re-arming closes the previous session.
    pub fn arm(&mut self, anchor_frame: i32, deterministic: bool, autoplay_active: bool) -> bool {
        self.close();
        self.targets.clear();
        self.set_targets.clear();
        if !deterministic || !autoplay_active {
            return false;
        }
        self.active = true;
        self.anchor_frame = anchor_frame;
        true
    }

    pub fn active(&self) -> bool {
        self.active
    }

    /// Register a target's fields (sorted ordinal).
    pub fn add_target(&mut self, name: &str, mut fields: Vec<String>) {
        fields.sort();
        self.targets.push(TraceTarget {
            name: name.to_string(),
            fields,
        });
    }

    /// Register entity-set fields of an owner, as `prefix.field`,
    /// sorted by full name.
    pub fn add_entity_sets(&mut self, prefix: &str, field_names: &[String]) {
        let mut names: Vec<String> = field_names
            .iter()
            .map(|f| format!("{prefix}.{f}"))
            .collect();
        names.sort();
        self.set_targets.extend(names);
    }

    /// Register pool type names (sorted ordinal).
    pub fn build_pool_types(&mut self, type_names: &[String]) {
        let mut names: Vec<String> = type_names.to_vec();
        names.sort();
        names.dedup();
        self.pool_types = names;
    }

    pub fn targets(&self) -> &[TraceTarget] {
        &self.targets
    }

    pub fn set_targets(&self) -> &[String] {
        &self.set_targets
    }

    pub fn pool_types(&self) -> &[String] {
        &self.pool_types
    }

    /// One tick: past the 70,000-frame bound the session closes.
    pub fn tick(&mut self, current_frame: i32) -> TraceTick {
        if !self.active {
            return TraceTick::Inactive;
        }
        if current_frame - self.anchor_frame > TRACE_FRAMES {
            self.close();
            return TraceTick::Closed;
        }
        TraceTick::Active
    }

    /// Note a key/value for the next emission (emission itself is
    /// the excluded format step; notes are held in first-seen
    /// order).
    pub fn note(&mut self, key: &str, value: &str) {
        if !self.active {
            return;
        }
        if !self.notes.contains_key(key) {
            self.note_order.push(key.to_string());
        }
        self.notes.insert(key.to_string(), value.to_string());
    }

    pub fn note_pos(&mut self, tag: &str, x: f32, y: f32) {
        let value = format!("{x},{y}");
        self.note(&format!("Pos.{tag}"), &value);
    }

    pub fn notes_in_order(&self) -> Vec<(&String, &String)> {
        self.note_order
            .iter()
            .filter_map(|k| self.notes.get(k).map(|v| (k, v)))
            .collect()
    }

    pub fn close(&mut self) {
        self.active = false;
        self.anchor_frame = -1;
        self.notes.clear();
        self.note_order.clear();
    }
}

// ---------------------------------------------------------------------------
// ReplayPlayer — the playback transport over estate-owned lines.
// (The recorded text lines are the host's parse of the excluded
// recorder format; the transport — phases, RLE expansion, seek,
// viewer pause/stop, menu-confirm holds, snapshot checks — is the
// adaptation.)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PlaybackPhase {
    None,
    ToMenu,
    ToKinshoko,
    WaitAnchor,
    Body,
    Tail,
    Handover,
}

/// One recorded input frame: a vector and the button mask
/// (bit 0 done, 1 cancel, 2 sub1, 3 sub2, 4 sp1, 5 l, 6 walker).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RecordedFrame {
    pub x: f32,
    pub y: f32,
    pub mask: i32,
}

impl RecordedFrame {
    pub fn neutral() -> Self {
        RecordedFrame::default()
    }
    pub fn press_done(&self) -> bool {
        self.mask & 1 != 0
    }
    pub fn press_cancel(&self) -> bool {
        self.mask & 2 != 0
    }
    pub fn press_sub1(&self) -> bool {
        self.mask & 4 != 0
    }
    pub fn press_sub2(&self) -> bool {
        self.mask & 8 != 0
    }
    pub fn press_sp1(&self) -> bool {
        self.mask & 16 != 0
    }
    pub fn press_l(&self) -> bool {
        self.mask & 32 != 0
    }
    pub fn walker_driven(&self) -> bool {
        self.mask & 64 != 0
    }
}

/// One body line of a replay, in estate-owned structured form.
#[derive(Clone, Debug, PartialEq)]
pub enum PlayerLine {
    Frame(RecordedFrame, i32),
    Directive(String),
    MouseOp(String),
    Pick(String),
    GuideOp(String),
    Snapshot(String),
}

/// A frame handed to the host, with the ops that ride it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExpandedFrame {
    pub frame: RecordedFrame,
    pub mouse_ops: Vec<String>,
    pub picks: Vec<String>,
    pub guide_ops: Vec<String>,
}

/// The five viewer-input edges for one transport tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewerEdges {
    pub pause: bool,
    pub left: bool,
    pub up: bool,
    pub down: bool,
    pub confirm: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlayerAction {
    /// No session (phase None) — the host's default frame.
    Inactive,
    Neutral,
    Press {
        func: String,
        talk_id: i32,
    },
    Frame(ExpandedFrame),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeekEvent {
    ToBoss,
    LandedFloor,
    LandedBoss,
    BossMissed,
    Cancelled,
}

pub const PREAMBLE_TIMEOUT_FRAMES: i32 = 1800;
pub const TAIL_TIMEOUT_FRAMES: i32 = 600;
pub const TOAST_INTERVAL_FRAMES: i32 = 900;
pub const SHARED_STOP_WAIT_FRAMES: i32 = 600;
pub const SEEK_CANCEL_HOLD_SEC: f32 = 0.6;
pub const MENU_CONFIRM_HOLD_SEC: f32 = 0.5;
pub const CHECK_INTERVAL: i32 = 600;

/// Facts for the snapshot check line.
#[derive(Clone, Debug, Default)]
pub struct SnapshotFacts {
    pub pos_x: f32,
    pub pos_y: f32,
    /// (active, hp, x, y) per enemy.
    pub enemies: Vec<(bool, i32, i32, i32)>,
    pub rng_state: u32,
    pub acme_exp: i32,
    pub floor: i32,
}

/// The snapshot line: position, active-enemy count, hp sum, a
/// position hash, RNG state, acme exp, floor.
pub fn check_snapshot(facts: &SnapshotFacts) -> String {
    let mut count = 0i32;
    let mut hp: i64 = 0;
    let mut hash: i64 = 0;
    for &(active, ehp, x, y) in &facts.enemies {
        if !active {
            continue;
        }
        count += 1;
        hp += ehp as i64;
        hash = hash * 31 + (x * 7 + y) as i64;
    }
    format!(
        "{} {} {} {} {} {} {} {}",
        facts.pos_x,
        facts.pos_y,
        count,
        hp,
        hash as u32,
        facts.rng_state,
        facts.acme_exp,
        facts.floor
    )
}

/// The chaos-night runtime stash.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChaosStash {
    pub session: bool,
    pub noise_win: bool,
    pub stick_pending: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartError {
    AlreadyActive,
    NotPlayable,
    EmptyBody,
    NoStartState,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TickEvent {
    None,
    Finished,
    FinishedAfterClear,
    FinishedChaos,
    Stopped,
    HandoverTailTimeout,
    HandoverSharedFallback,
    AbortPreEntry,
    ToastDue,
}

/// The playback transport state machine.
#[derive(Clone, Debug)]
pub struct ReplayTransport {
    phase: PlaybackPhase,
    body: Vec<PlayerLine>,
    body_index: usize,
    queue: VecDeque<ExpandedFrame>,
    rolls: Vec<String>,
    roll_index: usize,
    run_seed: u32,
    run_seeded: bool,
    file_replay_ver: i32,
    file_stage: i32,
    file_shared: bool,
    file_id: String,
    file_borrow: bool,
    file_clear_rank: i32,
    file_tier: i32,
    ends_at_defeat_menu: bool,
    chaos_run: bool,
    chaos_stash: Option<ChaosStash>,
    arm_frame: i32,
    preamble_frames: i32,
    tail_frames: i32,
    toast_frames: i32,
    shared_stopping: bool,
    shared_stop_frames: i32,
    body_index_at_stop: usize,
    play_cleared: bool,
    seek_state: String,
    seek_floor: i32,
    seek_boss: bool,
    seek_hold_sec: f32,
    seek_cancel_armed: bool,
    seek_landed: bool,
    hold_remain: f32,
    body_frames_consumed: i32,
    hold_checked_serial: i32,
    last_confirm_key: String,
    file_has_picks: bool,
    last_body_frame: RecordedFrame,
    outstanding_pick: Option<String>,
    check_diff_logged: bool,
    pending_snapshots: Vec<String>,
    last_body_logic_frame: i32,
    viewer_paused: bool,
    stop_requested: bool,
    viewer_menu_cursor: i32,
    defeat_watch: bool,
}

impl Default for ReplayTransport {
    fn default() -> Self {
        ReplayTransport {
            phase: PlaybackPhase::None,
            body: Vec::new(),
            body_index: 0,
            queue: VecDeque::new(),
            rolls: Vec::new(),
            roll_index: 0,
            run_seed: 0,
            run_seeded: false,
            file_replay_ver: 0,
            file_stage: -1,
            file_shared: false,
            file_id: String::new(),
            file_borrow: false,
            file_clear_rank: -1,
            file_tier: 1,
            ends_at_defeat_menu: false,
            chaos_run: false,
            chaos_stash: None,
            arm_frame: -1,
            preamble_frames: 0,
            tail_frames: 0,
            toast_frames: 0,
            shared_stopping: false,
            shared_stop_frames: 0,
            body_index_at_stop: 0,
            play_cleared: false,
            seek_state: String::new(),
            seek_floor: -1,
            seek_boss: true,
            seek_hold_sec: 0.0,
            seek_cancel_armed: false,
            seek_landed: false,
            hold_remain: 0.0,
            body_frames_consumed: 0,
            hold_checked_serial: -1,
            last_confirm_key: String::new(),
            file_has_picks: false,
            last_body_frame: RecordedFrame::neutral(),
            outstanding_pick: None,
            check_diff_logged: false,
            pending_snapshots: Vec::new(),
            last_body_logic_frame: -1,
            viewer_paused: false,
            stop_requested: false,
            viewer_menu_cursor: 0,
            defeat_watch: false,
        }
    }
}

impl ReplayTransport {
    pub fn phase(&self) -> PlaybackPhase {
        self.phase
    }

    pub fn is_active(&self) -> bool {
        self.phase != PlaybackPhase::None
    }

    pub fn is_driving(&self) -> bool {
        self.phase != PlaybackPhase::None && self.phase != PlaybackPhase::Handover
    }

    pub fn is_handed_over(&self) -> bool {
        self.phase == PlaybackPhase::Handover
    }

    pub fn is_after_anchor(&self, last_anchor_frame: i32) -> bool {
        self.is_driving() && self.arm_frame >= 0 && last_anchor_frame >= self.arm_frame
    }

    pub fn file_stage(&self) -> i32 {
        if self.phase == PlaybackPhase::None {
            -1
        } else {
            self.file_stage
        }
    }

    pub fn is_playing_shared(&self) -> bool {
        self.phase != PlaybackPhase::None && self.file_shared
    }

    pub fn is_playing_borrow(&self) -> bool {
        self.phase != PlaybackPhase::None && self.file_shared && self.file_borrow
    }

    /// Fast-forward: seeking, a debug speed above 1, or any
    /// fast-forward input held — only while driving the body,
    /// unpaused.
    pub fn is_fast_forward(&self, speed_multiplier: i32, input_held: bool) -> bool {
        if !self.is_driving() || self.phase < PlaybackPhase::Body || self.viewer_paused {
            return false;
        }
        if self.is_seeking() || speed_multiplier > 1 {
            return true;
        }
        input_held
    }

    pub fn mark_run_seeded(&mut self) {
        self.run_seeded = true;
    }

    pub fn run_seeded(&self) -> bool {
        self.run_seeded
    }

    /// Rolls are consumed in order; exhaustion returns `None`.
    pub fn next_recorded_roll(&mut self) -> Option<String> {
        let out = self.rolls.get(self.roll_index).cloned();
        if out.is_some() {
            self.roll_index += 1;
        }
        out
    }

    /// Hand control back on a desync: shared files begin their
    /// shared stop instead of handing over directly.
    pub fn hand_over(&mut self, _reason: &str) -> TickEvent {
        if !(self.is_driving() && self.phase >= PlaybackPhase::Body) {
            return TickEvent::None;
        }
        self.queue.clear();
        if self.file_shared {
            self.begin_shared_stop();
            return TickEvent::None;
        }
        self.phase = PlaybackPhase::Handover;
        TickEvent::None
    }

    fn begin_shared_stop(&mut self) {
        if self.shared_stopping {
            return;
        }
        self.shared_stopping = true;
        self.shared_stop_frames = 0;
        self.phase = PlaybackPhase::Tail;
        self.tail_frames = 0;
        self.body_index_at_stop = self.body_index;
        self.body_index = self.body.len();
        self.stop_requested = true;
    }

    // -- Seek ---------------------------------------------------------------

    pub fn seek_begin(&mut self, floor: i32, boss: bool) {
        self.seek_floor = floor;
        self.seek_boss = boss;
        self.seek_hold_sec = 0.0;
        self.seek_cancel_armed = false;
        self.seek_landed = false;
        self.seek_state = if floor >= 2 {
            "floor".to_string()
        } else {
            String::new()
        };
    }

    pub fn seek_state(&self) -> &str {
        if self.phase == PlaybackPhase::None {
            ""
        } else {
            &self.seek_state
        }
    }

    pub fn seek_floor(&self) -> i32 {
        if self.phase == PlaybackPhase::None || self.seek_state.is_empty() {
            -1
        } else {
            self.seek_floor
        }
    }

    pub fn is_seeking(&self) -> bool {
        self.is_driving() && (self.seek_state == "floor" || self.seek_state == "boss")
    }

    /// The toast text key for the current seek.
    pub fn seek_toast_key(&self) -> &'static str {
        if self.seek_state == "boss" {
            "replay_seek_boss"
        } else {
            "replay_seek_floor"
        }
    }

    pub fn on_floor_start(&mut self, floor_num: i32, boss_floor: bool) -> Option<SeekEvent> {
        if !self.is_driving() {
            return None;
        }
        if self.seek_state == "floor" && floor_num >= self.seek_floor {
            if boss_floor && self.seek_boss && floor_num == self.seek_floor {
                self.seek_state = "boss".to_string();
                return Some(SeekEvent::ToBoss);
            }
            return Some(self.seek_land(SeekEvent::LandedFloor));
        }
        if self.seek_state == "boss" && floor_num > self.seek_floor {
            return Some(self.seek_land(SeekEvent::BossMissed));
        }
        None
    }

    pub fn on_boss_spawn(&mut self, current_floor: i32) -> Option<SeekEvent> {
        if self.is_driving() && self.seek_state == "boss" {
            let _ = current_floor;
            return Some(self.seek_land(SeekEvent::LandedBoss));
        }
        None
    }

    fn seek_land(&mut self, event: SeekEvent) -> SeekEvent {
        self.seek_state = "done".to_string();
        self.seek_landed = true;
        self.toast_frames = 0;
        event
    }

    fn seek_cancel(&mut self) -> SeekEvent {
        self.seek_state = "cancel".to_string();
        self.seek_landed = true;
        self.toast_frames = 0;
        SeekEvent::Cancelled
    }

    /// Read-and-clear the seek-landed flag.
    pub fn take_seek_landed(&mut self) -> bool {
        let out = self.seek_landed;
        self.seek_landed = false;
        out
    }

    /// Holding fast-forward for 0.6 s (after a release arms the
    /// cancel) cancels the seek; a config cancel fires at once.
    pub fn tick_seek_cancel(
        &mut self,
        ff_down: bool,
        dt: f32,
        config_cancel: bool,
    ) -> Option<SeekEvent> {
        if !self.is_seeking() || self.viewer_paused {
            self.seek_hold_sec = 0.0;
            return None;
        }
        if config_cancel {
            return Some(self.seek_cancel());
        }
        if !ff_down {
            self.seek_cancel_armed = true;
            self.seek_hold_sec = 0.0;
            return None;
        }
        if self.seek_cancel_armed {
            self.seek_hold_sec += dt;
            if self.seek_hold_sec >= SEEK_CANCEL_HOLD_SEC {
                return Some(self.seek_cancel());
            }
        }
        None
    }

    // -- Menu-confirm hold ----------------------------------------------------

    pub fn tick_menu_confirm_hold(&mut self, dt: f32, fast_forward: bool) {
        if self.hold_remain <= 0.0 {
            return;
        }
        if self.phase != PlaybackPhase::Body
            || self.stop_requested
            || self.shared_stopping
            || fast_forward
        {
            self.hold_remain = 0.0;
        } else {
            self.hold_remain -= dt;
        }
    }

    /// Whether the next logic frame must wait: with picks in the
    /// file, the next frame's pick decides; without, a done-edge
    /// (or right-edge) transition decides, keyed by the host's
    /// current menu context. The same key never holds twice.
    pub fn hold_before_next_logic_frame(
        &mut self,
        next_pick: Option<&str>,
        next_press_done: bool,
        next_vector_x: f32,
        edge_context_key: Option<String>,
    ) -> bool {
        if self.hold_remain > 0.0 {
            return true;
        }
        if self.phase != PlaybackPhase::Body
            || self.viewer_paused
            || self.stop_requested
            || self.shared_stopping
        {
            return false;
        }
        if self.hold_checked_serial == self.body_frames_consumed {
            return false;
        }
        self.hold_checked_serial = self.body_frames_consumed;
        let key = if self.file_has_picks {
            match next_pick {
                Some(p) => p.to_string(),
                None => return false,
            }
        } else {
            let done_edge = self.last_body_frame.press_done() && !next_press_done;
            let right_edge = self.last_body_frame.x > 0.5
                && next_vector_x.partial_cmp(&0.5) != Some(std::cmp::Ordering::Greater);
            if !done_edge && !right_edge {
                return false;
            }
            match edge_context_key {
                Some(k) => k,
                None => return false,
            }
        };
        if key == self.last_confirm_key {
            return false;
        }
        self.last_confirm_key = key;
        self.hold_remain = MENU_CONFIRM_HOLD_SEC;
        true
    }

    /// The last pick among the M/C lines following body index `from`.
    pub fn peek_following_pick(&self, from: usize) -> Option<String> {
        let mut result = None;
        let mut i = from;
        while i < self.body.len() {
            match &self.body[i] {
                PlayerLine::MouseOp(_) => {}
                PlayerLine::Pick(p) => result = Some(p.clone()),
                _ => break,
            }
            i += 1;
        }
        result
    }

    fn reset_menu_confirm_hold(&mut self) {
        self.hold_remain = 0.0;
        self.body_frames_consumed = 0;
        self.hold_checked_serial = -1;
        self.last_confirm_key = String::new();
        self.last_body_frame = RecordedFrame::neutral();
        self.last_body_logic_frame = -1;
        self.file_has_picks = self.body.iter().any(|l| matches!(l, PlayerLine::Pick(_)));
    }

    pub fn mark_pick_handled(&mut self) {
        self.outstanding_pick = None;
    }

    /// A pick the host did not consume by logic-frame end hands
    /// the playback over.
    pub fn on_logic_frame_end(&mut self) -> bool {
        let outstanding = self.outstanding_pick.take();
        if outstanding.is_some() && self.is_driving() && self.phase == PlaybackPhase::Body {
            self.hand_over("pick_unconsumed");
            return true;
        }
        false
    }

    // -- Snapshot checks ------------------------------------------------------

    /// Consume snapshot lines waiting at the body index, comparing
    /// each against the current facts. Returns (recorded, matched)
    /// per line consumed.
    pub fn check_after_sim(
        &mut self,
        current_logic_frame: i32,
        facts: &SnapshotFacts,
    ) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        if !self.is_driving()
            || self.phase != PlaybackPhase::Body
            || self.last_body_logic_frame != current_logic_frame
            || !self.queue.is_empty()
        {
            return out;
        }
        let pending: Vec<String> = std::mem::take(&mut self.pending_snapshots);
        for recorded in pending {
            let now = check_snapshot(facts);
            out.push((recorded.clone(), recorded == now));
        }
        while self.body_index < self.body.len() {
            let PlayerLine::Snapshot(recorded) = &self.body[self.body_index] else {
                break;
            };
            let recorded = recorded.clone();
            self.body_index += 1;
            let now = check_snapshot(facts);
            out.push((recorded.clone(), recorded == now));
        }
        out
    }

    fn body_frame_out(&mut self, expanded: ExpandedFrame, logic_frame: i32) -> ExpandedFrame {
        if let Some(last) = expanded.picks.last() {
            self.outstanding_pick = Some(last.clone());
        }
        self.body_frames_consumed += 1;
        self.last_body_frame = expanded.frame;
        self.last_body_logic_frame = logic_frame;
        expanded
    }

    /// The body frame produced on this tick's logic frame, if any.
    pub fn body_frame_this_tick(&self, logic_frame: i32) -> Option<RecordedFrame> {
        if self.is_driving()
            && self.phase == PlaybackPhase::Body
            && self.last_body_logic_frame == logic_frame
        {
            Some(self.last_body_frame)
        } else {
            None
        }
    }

    // -- Start / consume / tick ------------------------------------------------

    /// Start a playback. Requires an idle transport, a playable
    /// version, a non-empty body, and a start state.
    pub fn start(
        &mut self,
        info: &ReplayInfo,
        body: Vec<PlayerLine>,
        rolls: Vec<String>,
        ends_at_defeat_menu: bool,
        has_start_state: bool,
        chaos_enabled: bool,
    ) -> Result<(), StartError> {
        if self.phase != PlaybackPhase::None {
            return Err(StartError::AlreadyActive);
        }
        if !is_playable(info) {
            return Err(StartError::NotPlayable);
        }
        if body.is_empty() {
            return Err(StartError::EmptyBody);
        }
        if !has_start_state {
            return Err(StartError::NoStartState);
        }
        self.body = body;
        self.rolls = rolls;
        self.roll_index = 0;
        self.body_index = 0;
        self.queue.clear();
        self.check_diff_logged = false;
        self.reset_menu_confirm_hold();
        self.file_shared = info.shared;
        self.file_id = if info.shared {
            info.id.clone()
        } else {
            String::new()
        };
        self.file_borrow = info.shared && info.borrow;
        self.file_clear_rank = info.clear_rank;
        self.file_tier = info.tier.max(1);
        self.run_seed = info.seed;
        self.run_seeded = false;
        self.file_replay_ver = info.replay_ver;
        self.file_stage = info.stage;
        self.ends_at_defeat_menu = ends_at_defeat_menu;
        self.chaos_run = info.stage == 5 && chaos_enabled;
        self.shared_stopping = false;
        self.shared_stop_frames = 0;
        self.play_cleared = false;
        self.phase = PlaybackPhase::ToMenu;
        self.reset_stop_input();
        self.arm_frame = -1;
        self.preamble_frames = 0;
        self.tail_frames = 0;
        self.toast_frames = 0;
        self.seek_begin(info.seek_floor, info.seek_boss);
        Ok(())
    }

    fn press(
        &mut self,
        func: String,
        talk_id: i32,
        next: PlaybackPhase,
        logic_frame: i32,
    ) -> PlayerAction {
        let _ = talk_id;
        self.phase = next;
        if next == PlaybackPhase::WaitAnchor {
            self.arm_frame = logic_frame;
        }
        PlayerAction::Press { func, talk_id }
    }

    /// Consume one frame for the current phase.
    pub fn consume_frame(
        &mut self,
        menu_target: &str,
        menu_scrolling: bool,
        last_anchor_frame: i32,
        logic_frame: i32,
    ) -> PlayerAction {
        match self.phase {
            PlaybackPhase::ToMenu => {
                if menu_target == "ホーム" && !menu_scrolling {
                    if self.chaos_run {
                        return self.enter_chaos_night(logic_frame);
                    }
                    return self.press(
                        "禁書庫選択".to_string(),
                        3,
                        PlaybackPhase::ToKinshoko,
                        logic_frame,
                    );
                }
                PlayerAction::Neutral
            }
            PlaybackPhase::ToKinshoko => {
                if menu_target == "禁書庫選択" && !menu_scrolling {
                    let func = format!("探索選択{:02}", self.file_stage);
                    return self.press(func, -1, PlaybackPhase::WaitAnchor, logic_frame);
                }
                PlayerAction::Neutral
            }
            PlaybackPhase::WaitAnchor => {
                if self.arm_frame >= 0 && last_anchor_frame >= self.arm_frame {
                    self.phase = PlaybackPhase::Body;
                    return self.consume_frame(
                        menu_target,
                        menu_scrolling,
                        last_anchor_frame,
                        logic_frame,
                    );
                }
                PlayerAction::Neutral
            }
            PlaybackPhase::Body => {
                if let Some(expanded) = self.queue.pop_front() {
                    return PlayerAction::Frame(self.body_frame_out(expanded, logic_frame));
                }
                if let Some(expanded) = self.next_body_frame() {
                    return PlayerAction::Frame(self.body_frame_out(expanded, logic_frame));
                }
                if self.body_index >= self.body.len() {
                    self.phase = PlaybackPhase::Tail;
                    self.tail_frames = 0;
                }
                PlayerAction::Neutral
            }
            PlaybackPhase::Tail => PlayerAction::Neutral,
            PlaybackPhase::Handover => PlayerAction::Neutral,
            PlaybackPhase::None => PlayerAction::Inactive,
        }
    }

    fn next_body_frame(&mut self) -> Option<ExpandedFrame> {
        while self.body_index < self.body.len() {
            let line = self.body[self.body_index].clone();
            self.body_index += 1;
            match line {
                PlayerLine::Frame(frame, count) => {
                    let count = count.max(1);
                    let (mouse_ops, picks, guide_ops) = self.read_following_ops();
                    for i in 1..count {
                        let mut item = ExpandedFrame {
                            frame,
                            ..Default::default()
                        };
                        if i == count - 1 {
                            item.mouse_ops = mouse_ops.clone();
                            item.picks = picks.clone();
                            item.guide_ops = guide_ops.clone();
                        }
                        self.queue.push_back(item);
                    }
                    let mut first = ExpandedFrame {
                        frame,
                        ..Default::default()
                    };
                    if count == 1 {
                        first.mouse_ops = mouse_ops;
                        first.picks = picks;
                        first.guide_ops = guide_ops;
                    }
                    return Some(first);
                }
                PlayerLine::Snapshot(recorded) => {
                    // Snapshot lines are held for check_after_sim,
                    // which compares them at the frame they follow.
                    self.pending_snapshots.push(recorded);
                }
                PlayerLine::Directive(_) => {
                    let (mouse_ops, picks, guide_ops) = self.read_following_ops();
                    return Some(ExpandedFrame {
                        frame: RecordedFrame::neutral(),
                        mouse_ops,
                        picks,
                        guide_ops,
                    });
                }
                PlayerLine::MouseOp(op) => {
                    return Some(ExpandedFrame {
                        mouse_ops: vec![op],
                        ..Default::default()
                    });
                }
                PlayerLine::Pick(p) => {
                    return Some(ExpandedFrame {
                        picks: vec![p],
                        ..Default::default()
                    });
                }
                PlayerLine::GuideOp(g) => {
                    return Some(ExpandedFrame {
                        guide_ops: vec![g],
                        ..Default::default()
                    });
                }
            }
        }
        None
    }

    fn read_following_ops(&mut self) -> (Vec<String>, Vec<String>, Vec<String>) {
        let mut mouse = Vec::new();
        let mut picks = Vec::new();
        let mut guide = Vec::new();
        while self.body_index < self.body.len() {
            match &self.body[self.body_index] {
                PlayerLine::MouseOp(op) => mouse.push(op.clone()),
                PlayerLine::Pick(p) => picks.push(p.clone()),
                PlayerLine::GuideOp(g) => guide.push(g.clone()),
                _ => break,
            }
            self.body_index += 1;
        }
        (mouse, picks, guide)
    }

    /// Apply a directive line: the two known directives reset the
    /// latched cursor or the logic accumulators; anything else is
    /// ignored. A migrating recorder also re-records it.
    pub fn apply_directive(&self, line: &str) -> &'static str {
        match line {
            "RESET_LATCHED" => "reset_latched",
            "DET_ALIGN" => "det_align",
            _ => "ignored",
        }
    }

    /// The per-frame tick: end-of-run detection, stop handling,
    /// preamble/tail timeouts, and the toast cadence.
    pub fn tick(
        &mut self,
        menu_target: &str,
        start_state_active: bool,
        chaos_run_end: bool,
        can_stop: bool,
        is_defeat_menu: bool,
    ) -> TickEvent {
        if self.phase == PlaybackPhase::None {
            return TickEvent::None;
        }
        if self.phase >= PlaybackPhase::Body && menu_target == "探索完全完了" {
            self.play_cleared = true;
        }
        if self.phase >= PlaybackPhase::Body && chaos_run_end {
            self.finish_chaos();
            return TickEvent::FinishedChaos;
        }
        if self.phase >= PlaybackPhase::Body && self.stop_requested && can_stop {
            self.stop();
            return TickEvent::Stopped;
        }
        if self.phase >= PlaybackPhase::Body && menu_target == "ホーム" && !start_state_active {
            self.finish();
            return TickEvent::Finished;
        }
        if self.phase < PlaybackPhase::Body {
            self.preamble_frames += 1;
            if self.preamble_frames > PREAMBLE_TIMEOUT_FRAMES {
                self.abort_before_entry();
                return TickEvent::AbortPreEntry;
            }
            return TickEvent::None;
        }
        if self.shared_stopping {
            if menu_target == "禁書庫選択" {
                self.abort_before_entry();
                return TickEvent::AbortPreEntry;
            }
            self.shared_stop_frames += 1;
            if self.shared_stop_frames > SHARED_STOP_WAIT_FRAMES {
                self.shared_stopping = false;
                self.stop_requested = false;
                self.phase = PlaybackPhase::Handover;
                return TickEvent::HandoverSharedFallback;
            }
            return TickEvent::None;
        }
        if self.phase == PlaybackPhase::Tail {
            self.tail_frames += 1;
            if self.tail_frames > TAIL_TIMEOUT_FRAMES {
                if self.play_cleared || (self.ends_at_defeat_menu && is_defeat_menu) {
                    if can_stop {
                        self.finish_after_clear();
                        return TickEvent::FinishedAfterClear;
                    }
                    return TickEvent::None;
                }
                if self.file_shared {
                    self.begin_shared_stop();
                    return TickEvent::None;
                }
                self.phase = PlaybackPhase::Handover;
                return TickEvent::HandoverTailTimeout;
            }
            return TickEvent::None;
        }
        if self.is_driving() && self.phase >= PlaybackPhase::Body {
            self.toast_frames += 1;
            if self.toast_frames >= TOAST_INTERVAL_FRAMES {
                self.toast_frames = 0;
                return TickEvent::ToastDue;
            }
        }
        TickEvent::None
    }

    fn finish(&mut self) {
        self.reset_stop_input();
        self.phase = PlaybackPhase::None;
        self.queue.clear();
        self.shared_stopping = false;
        self.file_shared = false;
        self.file_id = String::new();
        self.file_borrow = false;
        self.restore_chaos_runtime();
    }

    fn finish_after_clear(&mut self) {
        self.shared_stopping = false;
        self.file_shared = false;
        self.file_id = String::new();
        self.file_borrow = false;
        self.phase = PlaybackPhase::None;
        self.queue.clear();
        self.restore_chaos_runtime();
    }

    fn abort_before_entry(&mut self) {
        self.phase = PlaybackPhase::None;
        self.queue.clear();
        self.shared_stopping = false;
        self.file_shared = false;
        self.file_id = String::new();
        self.file_borrow = false;
        self.restore_chaos_runtime();
    }

    fn enter_chaos_night(&mut self, logic_frame: i32) -> PlayerAction {
        let func = format!("探索選択{:02}", self.file_stage);
        self.press(func, -1, PlaybackPhase::WaitAnchor, logic_frame)
    }

    fn finish_chaos(&mut self) {
        self.phase = PlaybackPhase::None;
        self.queue.clear();
        self.shared_stopping = false;
        self.file_shared = false;
        self.file_id = String::new();
        self.file_borrow = false;
        self.restore_chaos_runtime();
    }

    /// Stash the host's chaos runtime state for the run's duration.
    pub fn stash_chaos_runtime(&mut self, stash: ChaosStash) {
        self.chaos_stash = Some(stash);
    }

    /// Take the stash back at the end of a chaos run.
    pub fn restore_chaos_runtime(&mut self) -> Option<ChaosStash> {
        self.chaos_stash.take()
    }

    /// A debug-play request: a changed, non-empty configured path
    /// starts a fresh playback request for that path.
    pub fn debug_play_request(previous: &str, current: &str) -> Option<String> {
        if current != previous && !current.is_empty() {
            Some(current.to_string())
        } else {
            None
        }
    }

    // -- Viewer input ---------------------------------------------------------

    pub fn is_viewer_paused(&self) -> bool {
        self.viewer_paused && self.is_driving()
    }

    pub fn viewer_menu_cursor(&self) -> i32 {
        self.viewer_menu_cursor
    }

    pub fn set_viewer_paused(&mut self, pause: bool) {
        self.viewer_paused = pause;
        self.viewer_menu_cursor = 0;
    }

    /// Stop is requestable from the pause menu only after handover.
    pub fn request_stop_from_pause_menu(&mut self) {
        if self.phase == PlaybackPhase::Handover {
            self.request_stop();
        }
    }

    pub fn request_stop(&mut self) {
        self.stop_requested = true;
    }

    /// Whether a stop may land now: an exploration menu (or the
    /// seiheki selection), no clear-logo animation, no level-up
    /// window.
    pub fn can_stop_now(menu_target: &str, clear_logo_anime: bool, lvup_view: bool) -> bool {
        if !menu_target.starts_with("探索") && menu_target != "性癖選択" {
            return false;
        }
        if clear_logo_anime || lvup_view {
            return false;
        }
        true
    }

    /// Stop the playback: restore and return to the viewer.
    /// Returns (consumed lines, total lines, was shared stop).
    pub fn stop(&mut self) -> (usize, usize, bool) {
        let shared = self.shared_stopping;
        let consumed = if shared {
            self.body_index_at_stop
        } else {
            self.body_index
        };
        let total = self.body.len();
        self.shared_stopping = false;
        self.file_shared = false;
        self.file_id = String::new();
        self.file_borrow = false;
        self.phase = PlaybackPhase::None;
        self.queue.clear();
        self.restore_chaos_runtime();
        self.reset_stop_input();
        (consumed, total, shared)
    }

    /// Where a stop returns to: the defeat watch when it is
    /// replaying, else home.
    pub fn return_to_viewer(&self) -> &'static str {
        if self.defeat_watch {
            "defeat_watch"
        } else {
            "home"
        }
    }

    pub fn set_defeat_watch(&mut self, on: bool) {
        self.defeat_watch = on;
    }

    fn reset_stop_input(&mut self) {
        self.stop_requested = false;
        self.viewer_paused = false;
        self.viewer_menu_cursor = 0;
    }

    /// Viewer input edges: pause toggle, pause-menu navigation,
    /// resume, and stop selection. `menu_func` is the host's name
    /// for the menu row under the cursor. Returns an event name.
    pub fn update_viewer_input(
        &mut self,
        edges: ViewerEdges,
        menu_row_count: i32,
        menu_func: Option<&str>,
    ) -> &'static str {
        if self.phase < PlaybackPhase::Body {
            return "none";
        }
        if self.phase != PlaybackPhase::Handover {
            if edges.pause {
                self.set_viewer_paused(!self.viewer_paused);
                return if self.viewer_paused {
                    "paused"
                } else {
                    "resumed"
                };
            }
            if self.viewer_paused {
                if (edges.up || edges.down) && menu_row_count > 0 {
                    let delta = if edges.down { 1 } else { -1 };
                    self.viewer_menu_cursor =
                        (self.viewer_menu_cursor + delta).clamp(0, menu_row_count - 1);
                    return "cursor";
                }
                if edges.left {
                    self.set_viewer_paused(false);
                    return "resumed";
                }
                if edges.confirm {
                    match menu_func {
                        Some("視聴ポーズ再開") => {
                            self.set_viewer_paused(false);
                            return "resumed";
                        }
                        Some("視聴ポーズ再生終了") => {
                            self.request_stop();
                            return "stop_requested";
                        }
                        _ => return "none",
                    }
                }
            }
        }
        "none"
    }

    /// A toast is shown only for a non-empty message.
    pub fn toast<'a>(&self, message: &'a str) -> Option<&'a str> {
        if message.is_empty() {
            None
        } else {
            Some(message)
        }
    }
}
