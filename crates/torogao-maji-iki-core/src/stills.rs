//! Still-set content (S4): the `EroSurv*` still families and
//! their sequencing, per Q7 (resolved from the recovered code,
//! cited in the programme's Q-RESOLUTIONS.md).
//!
//! Q7 semantics, implemented exactly:
//!
//! - The timed families are sequenced by one controller:
//!   a frame counter increments once per logic tick and the
//!   sequence advances when `counter >= frame.duration`;
//!   advance is tick-count only — input and story state select
//!   WHICH sequence plays, they never advance frames.
//! - Sequence data is per-sequence, parsed from the FADV
//!   image-id encoding `imageId|duration|imageId|duration|…`
//!   with a trailing `|ONCE` (one-shot, clamp on the last
//!   frame) or `|LOOP:#n` (loop back to frame n; default is
//!   loop-from-0). Trailing letters on a duration token are
//!   shake/breathe effects, not time. Frames whose parsed
//!   duration is <= 0 are dropped. A single bare imageId, an
//!   empty string, or `非表示` is a static single frame.
//! - The sibling parser's default duration, when a frame
//!   carries none, is 20 ticks.
//! - The timed family is chosen per character by name
//!   (ミサキ→`EroSurv_1`, ユキノ→`EroSurv_2`, リコ→`EroSurv_3`,
//!   ヒカリ→`EroSurv_4`, コハル→`EroSurv_5`; unknown names fall
//!   back to `EroSurv_1`), and a frame's texture is
//!   `base + "_" + imageId`.
//! - The other EroSurv families are NOT timed sequences: they
//!   are static, state-selected swaps with no code-side timing
//!   (`EroSurv_T0..T5` per-character textures, `EroSurv07_1/_4`
//!   body textures, `EroSurv_S1_2` battle form / `EroSurv_S1_3`
//!   cat form, `EroSurv12` background atlas).
//! - `EroSurv_3_f_anime` carries one further mechanism,
//!   FrameSpurt: a 5-frame cell animation whose interval comes
//!   from the FADV data. The source applies a randomised wait
//!   (±40% jitter); this deterministic runtime plays the base
//!   interval exactly and does not reproduce the jitter —
//!   named here, per D-1397 determinism, not silently dropped.

/// One still family of the census, by its source texture base.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StillFamily {
    /// Timed per-character family `EroSurv_1`..`EroSurv_5`.
    Timed(u8),
    /// Static per-character texture `EroSurv_T0`..`EroSurv_T5`.
    SchoolT(u8),
    /// Sex-room body texture `EroSurv07_1`.
    Body07_1,
    /// Sex-room body texture `EroSurv07_4`.
    Body07_4,
    /// Battle form `EroSurv_S1_2`.
    BattleForm,
    /// Cat form `EroSurv_S1_3`.
    CatForm,
    /// Background atlas `EroSurv12`.
    Background12,
    /// FrameSpurt cell animation `EroSurv_3_f_anime`.
    FrameSpurt3,
}

impl StillFamily {
    /// The source texture base name.
    #[must_use]
    pub fn base_name(self) -> String {
        match self {
            StillFamily::Timed(n) => format!("EroSurv_{n}"),
            StillFamily::SchoolT(n) => format!("EroSurv_T{n}"),
            StillFamily::Body07_1 => "EroSurv07_1".to_string(),
            StillFamily::Body07_4 => "EroSurv07_4".to_string(),
            StillFamily::BattleForm => "EroSurv_S1_2".to_string(),
            StillFamily::CatForm => "EroSurv_S1_3".to_string(),
            StillFamily::Background12 => "EroSurv12".to_string(),
            StillFamily::FrameSpurt3 => "EroSurv_3_f_anime".to_string(),
        }
    }

    /// Whether the family is a timed sequence (Q7): only the
    /// per-character `EroSurv_1..5` families are.
    #[must_use]
    pub fn is_timed(self) -> bool {
        matches!(self, StillFamily::Timed(_))
    }

    /// Every still family the census names, for reconciliation
    /// and gate enumeration: 5 timed + 6 school + 2 body +
    /// battle + cat + background + spurt = 16 families.
    pub const ALL: [StillFamily; 16] = [
        StillFamily::Timed(1),
        StillFamily::Timed(2),
        StillFamily::Timed(3),
        StillFamily::Timed(4),
        StillFamily::Timed(5),
        StillFamily::SchoolT(0),
        StillFamily::SchoolT(1),
        StillFamily::SchoolT(2),
        StillFamily::SchoolT(3),
        StillFamily::SchoolT(4),
        StillFamily::SchoolT(5),
        StillFamily::Body07_1,
        StillFamily::Body07_4,
        StillFamily::BattleForm,
        StillFamily::CatForm,
        StillFamily::Background12,
    ];

    /// The FrameSpurt family, enumerated separately because it
    /// is a cell animation on the timed family's sheet, not a
    /// state swap.
    pub const SPURT: StillFamily = StillFamily::FrameSpurt3;
}

/// The Q7 per-character timed-family selection, by the
/// character's Japanese name (the source's selection key).
/// Unknown names fall back to `EroSurv_1`, as the source does.
#[must_use]
pub fn timed_family_for_character_name(name_ja: &str) -> StillFamily {
    match name_ja {
        "ミサキ" => StillFamily::Timed(1),
        "ユキノ" => StillFamily::Timed(2),
        "リコ" => StillFamily::Timed(3),
        "ヒカリ" => StillFamily::Timed(4),
        "コハル" => StillFamily::Timed(5),
        _ => StillFamily::Timed(1),
    }
}

/// One still frame's AdvEffectUtil letter effects, parsed from
/// the duration token's suffix exactly as the source's
/// `AdvEffectUtil.ParseDurationWithEffects` parses them
/// (0.551 decompile, `AdvEffectUtil.cs:232-…`): `yy` shake-X
/// (yoko), `ty` shake-Y (tate), `ky` shake-scale, `br` breathe,
/// each followed by a level digit 0..=2. (The token's name for
/// the axes is the source's: yoko drives offsetX, tate offsetY.)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LetterEffects {
    pub shake_yoko: Option<u8>,
    pub shake_tate: Option<u8>,
    pub shake_scale: Option<u8>,
    pub breathe: Option<u8>,
}

impl LetterEffects {
    /// True when the frame carries no letter effect.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.shake_yoko.is_none()
            && self.shake_tate.is_none()
            && self.shake_scale.is_none()
            && self.breathe.is_none()
    }
}

/// Parse a duration token's effect suffix (the part after the
/// leading digits, as `StillFrame.effects` carries it). A code
/// only takes a level when a digit 0..=2 follows it, matching
/// the source's guard (`num + 2 < len` + range check).
#[must_use]
pub fn parse_letter_effects(effects: &str) -> LetterEffects {
    let level = |code: &str| -> Option<u8> {
        let bytes = effects.as_bytes();
        let needle = code.as_bytes();
        if needle.len() > bytes.len() {
            return None;
        }
        for i in 0..=(bytes.len() - needle.len()) {
            if &bytes[i..i + needle.len()] == needle {
                if let Some(d) = bytes.get(i + needle.len()) {
                    if (b'0'..=b'2').contains(d) {
                        return Some(d - b'0');
                    }
                }
            }
        }
        None
    };
    LetterEffects {
        shake_yoko: level("yy"),
        shake_tate: level("ty"),
        shake_scale: level("ky"),
        breathe: level("br"),
    }
}

/// The evaluated letter motion for one frame: placement offsets
/// (fractions of the stage height, the source's relative units)
/// and scale multipliers. This is the source's
/// `AdvAnimController.ComputeShake` (0.551 decompile,
/// `AdvAnimController.cs:82-127`) with its exact per-level
/// amplitude/frequency tables — an adaptation of the mechanism
/// to the estate's still player (MAP B-9 NATIVE / B-10
/// ADAPTED), not a re-derivation. `frame_counter` drives the
/// shake terms; `shake_timer` drives breathe, as in the source.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LetterMotion {
    pub offset_x: f64,
    pub offset_y: f64,
    pub scale_x: f64,
    pub scale_y: f64,
}

/// Evaluate the letter motion at a counter position.
#[must_use]
pub fn letter_motion(fx: &LetterEffects, frame_counter: f64, shake_timer: f64) -> LetterMotion {
    let mut m = LetterMotion {
        offset_x: 0.0,
        offset_y: 0.0,
        scale_x: 1.0,
        scale_y: 1.0,
    };
    if let Some(l) = fx.shake_yoko {
        const AMP: [f64; 3] = [0.003, 0.006, 0.012];
        const FREQ: [f64; 3] = [0.15, 0.2, 0.25];
        m.offset_x = (frame_counter * FREQ[l as usize]).sin() * AMP[l as usize];
    }
    if let Some(l) = fx.shake_tate {
        const AMP: [f64; 3] = [0.002, 0.004, 0.008];
        const FREQ: [f64; 3] = [0.15, 0.2, 0.25];
        m.offset_y = (frame_counter * FREQ[l as usize]).sin() * AMP[l as usize];
    }
    if let Some(l) = fx.shake_scale {
        const AMP: [f64; 3] = [0.01, 0.02, 0.04];
        const FREQ: [f64; 3] = [0.1, 0.15, 0.2];
        let d = (frame_counter * FREQ[l as usize]).sin() * AMP[l as usize];
        m.scale_x = 1.0 + d;
        m.scale_y = 1.0 + d;
    }
    if let Some(l) = fx.breathe {
        const AMP: [f64; 3] = [0.004, 0.015, 0.025];
        const FREQ: [f64; 3] = [0.03, 0.07, 0.1];
        let d = (shake_timer * FREQ[l as usize]).sin() * AMP[l as usize];
        m.scale_y = 1.0 + d;
        m.offset_y += d * 0.3;
    }
    m
}

/// How a parsed sequence ends its run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopMode {
    /// Loop back to frame 0 (the default, no tail directive).
    FromStart,
    /// Loop back to frame n (`|LOOP:#n`).
    From(usize),
    /// One-shot (`|ONCE`): clamp on the last frame and stop.
    Once,
}

/// One frame of a still sequence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StillFrame {
    pub image_id: String,
    /// Duration in logic ticks.
    pub duration: u32,
    /// Trailing effect letters on the duration token
    /// (shake/breathe effects — carried, never read as time).
    pub effects: String,
}

/// A parsed still sequence (Q7 data form).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StillSequence {
    pub frames: Vec<StillFrame>,
    pub mode: LoopMode,
    /// True when the source data is a static single frame
    /// (bare id / empty / hidden): not playing, by the source's
    /// own rule.
    pub is_static: bool,
}

/// Split a duration token into (ticks, effect letters): the
/// leading integer is time; trailing letters are effects.
fn parse_duration_token(token: &str) -> (i64, String) {
    let digits: String = token.chars().take_while(char::is_ascii_digit).collect();
    let effects: String = token.chars().skip(digits.len()).collect();
    (digits.parse::<i64>().unwrap_or(0), effects)
}

/// Parse the FADV image-id encoding (Q7 core parser semantics):
/// `imageId|duration|…` with `|ONCE` / `|LOOP:#n` tails;
/// frames with duration <= 0 are dropped; a bare id, an empty
/// string, or `非表示` is a static single frame.
#[must_use]
pub fn parse_fadv_sequence(data: &str) -> StillSequence {
    parse_sequence(data, None)
}

/// Parse with the sibling parser's rule: a frame carrying no
/// duration gets the default of 20 ticks.
#[must_use]
pub fn parse_sequence_with_default_duration(data: &str) -> StillSequence {
    parse_sequence(data, Some(20))
}

fn parse_sequence(data: &str, default_duration: Option<u32>) -> StillSequence {
    let trimmed = data.trim();
    if trimmed.is_empty() || trimmed == "非表示" {
        return StillSequence {
            frames: vec![StillFrame {
                image_id: trimmed.to_string(),
                duration: 1,
                effects: String::new(),
            }],
            mode: LoopMode::FromStart,
            is_static: true,
        };
    }
    let mut tokens: Vec<&str> = trimmed.split('|').collect();
    let mut mode = LoopMode::FromStart;
    if let Some(last) = tokens.last().copied() {
        if last == "ONCE" {
            mode = LoopMode::Once;
            tokens.pop();
        } else if let Some(rest) = last.strip_prefix("LOOP:") {
            let n: usize = rest.trim_start_matches('#').parse().unwrap_or(0);
            mode = LoopMode::From(n);
            tokens.pop();
        }
    }
    if tokens.len() == 1 {
        return StillSequence {
            frames: vec![StillFrame {
                image_id: tokens[0].to_string(),
                duration: 1,
                effects: String::new(),
            }],
            mode,
            is_static: true,
        };
    }
    let mut frames = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let image_id = tokens[i];
        let (duration, effects) = if i + 1 < tokens.len() {
            parse_duration_token(tokens[i + 1])
        } else {
            match default_duration {
                Some(d) => (i64::from(d), String::new()),
                None => (0, String::new()),
            }
        };
        i += 2;
        if duration <= 0 {
            continue; // the core parser drops these frames
        }
        frames.push(StillFrame {
            image_id: image_id.to_string(),
            duration: duration as u32,
            effects,
        });
    }
    StillSequence {
        frames,
        mode,
        is_static: false,
    }
}

/// The Q7 sequence controller: tick-count advance only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SequencePlayer {
    sequence: StillSequence,
    current: usize,
    counter: u32,
    playing: bool,
}

impl SequencePlayer {
    /// A player at frame 0. Static sequences never play.
    pub fn new(sequence: StillSequence) -> SequencePlayer {
        let playing = !sequence.is_static && sequence.frames.len() > 1;
        SequencePlayer {
            sequence,
            current: 0,
            counter: 0,
            playing,
        }
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// The current frame's AdvEffectUtil effect suffix
    /// (empty string when the sequence has no such frame).
    pub fn current_frame_effects(&self) -> &str {
        self.sequence
            .frames
            .get(self.current)
            .map(|f| f.effects.as_str())
            .unwrap_or("")
    }

    pub fn current_index(&self) -> usize {
        self.current
    }

    /// The current frame's texture name for `family`:
    /// `base + "_" + imageId` (Q7).
    pub fn current_texture(&self, family: StillFamily) -> Option<String> {
        let frame = self.sequence.frames.get(self.current)?;
        if frame.image_id.is_empty() || frame.image_id == "非表示" {
            return None;
        }
        Some(format!("{}_{}", family.base_name(), frame.image_id))
    }

    /// Advance one logic tick: the counter increments; on
    /// reaching the frame's duration the sequence advances —
    /// looping per its mode, or stopping on the last frame
    /// when one-shot.
    pub fn tick(&mut self) {
        if !self.playing {
            return;
        }
        let Some(frame) = self.sequence.frames.get(self.current) else {
            self.playing = false;
            return;
        };
        self.counter += 1;
        if self.counter < frame.duration {
            return;
        }
        self.counter = 0;
        let last = self.sequence.frames.len() - 1;
        if self.current < last {
            self.current += 1;
        } else {
            match self.sequence.mode {
                LoopMode::FromStart => self.current = 0,
                LoopMode::From(n) => self.current = n.min(last),
                LoopMode::Once => self.playing = false,
            }
        }
    }
}

/// A static, state-selected still swap (the non-FADV
/// families): the texture is the family base plus the state
/// image id, with no timing of any kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaticSwap {
    pub family: StillFamily,
    pub image_id: String,
}

impl StaticSwap {
    pub fn new(family: StillFamily, image_id: &str) -> StaticSwap {
        assert!(
            !family.is_timed(),
            "timed families play sequences, not static swaps"
        );
        StaticSwap {
            family,
            image_id: image_id.to_string(),
        }
    }

    /// The texture this state selects: for the atlas/body
    /// families the base name itself when no image id is
    /// carried, else `base + "_" + imageId`.
    #[must_use]
    pub fn texture_name(&self) -> String {
        if self.image_id.is_empty() {
            self.family.base_name()
        } else {
            format!("{}_{}", self.family.base_name(), self.image_id)
        }
    }
}

/// FrameSpurt (on `EroSurv_3_f_anime`): a 5-frame cell
/// animation at a data-supplied base interval. Deterministic
/// form: the interval is played exactly; the source's ±40%
/// randomised wait is NOT reproduced (named in the module
/// docs — determinism over jitter, D-1397).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameSpurt {
    pub interval_ticks: u32,
    current: u32,
    counter: u32,
}

impl FrameSpurt {
    /// The spurt's frame count, from the census.
    pub const FRAME_COUNT: u32 = 5;

    pub fn new(interval_ticks: u32) -> FrameSpurt {
        assert!(interval_ticks > 0, "interval must be positive");
        FrameSpurt {
            interval_ticks,
            current: 0,
            counter: 0,
        }
    }

    pub fn current_cell(&self) -> u32 {
        self.current
    }

    pub fn tick(&mut self) {
        self.counter += 1;
        if self.counter >= self.interval_ticks {
            self.counter = 0;
            self.current = (self.current + 1) % Self::FRAME_COUNT;
        }
    }

    #[must_use]
    pub fn texture_name(&self) -> String {
        format!("{}_{}", StillFamily::FrameSpurt3.base_name(), self.current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fadv_encoding_parses_pairs_effects_and_tails() {
        let seq = parse_fadv_sequence("3|20|5|30s|7|10|ONCE");
        assert_eq!(seq.frames.len(), 3);
        assert_eq!(seq.frames[0].duration, 20);
        assert_eq!(seq.frames[1].effects, "s");
        assert_eq!(seq.mode, LoopMode::Once);
        let looping = parse_fadv_sequence("1|10|2|10|LOOP:#1");
        assert_eq!(looping.mode, LoopMode::From(1));
        let plain = parse_fadv_sequence("1|10|2|10");
        assert_eq!(plain.mode, LoopMode::FromStart);
    }

    #[test]
    fn nonpositive_durations_drop_and_bare_ids_are_static() {
        let seq = parse_fadv_sequence("1|0|2|-5|3|10");
        assert_eq!(seq.frames.len(), 1);
        assert_eq!(seq.frames[0].image_id, "3");
        assert!(parse_fadv_sequence("7").is_static);
        assert!(parse_fadv_sequence("").is_static);
        assert!(parse_fadv_sequence("非表示").is_static);
    }

    #[test]
    fn sibling_default_duration_is_20_ticks() {
        let seq = parse_sequence_with_default_duration("4|10|5");
        assert_eq!(seq.frames.len(), 2);
        assert_eq!(seq.frames[1].duration, 20);
        // The core parser drops that same trailing frame.
        assert_eq!(parse_fadv_sequence("4|10|5").frames.len(), 1);
    }

    #[test]
    fn player_advances_on_tick_count_only() {
        let mut player = SequencePlayer::new(parse_fadv_sequence("1|3|2|2|ONCE"));
        let family = StillFamily::Timed(3);
        assert_eq!(
            player.current_texture(family).as_deref(),
            Some("EroSurv_3_1")
        );
        for _ in 0..3 {
            player.tick();
        }
        assert_eq!(
            player.current_texture(family).as_deref(),
            Some("EroSurv_3_2")
        );
        for _ in 0..2 {
            player.tick();
        }
        assert!(!player.is_playing(), "ONCE stops on the last frame");
        assert_eq!(
            player.current_texture(family).as_deref(),
            Some("EroSurv_3_2")
        );
    }

    #[test]
    fn loop_hash_n_returns_to_frame_n() {
        let mut player = SequencePlayer::new(parse_fadv_sequence("1|1|2|1|3|1|LOOP:#1"));
        player.tick();
        player.tick();
        player.tick();
        assert_eq!(player.current_index(), 1);
    }

    #[test]
    fn character_family_selection_and_fallback() {
        assert_eq!(
            timed_family_for_character_name("ミサキ"),
            StillFamily::Timed(1)
        );
        assert_eq!(
            timed_family_for_character_name("コハル"),
            StillFamily::Timed(5)
        );
        assert_eq!(
            timed_family_for_character_name("アリナ"),
            StillFamily::Timed(1)
        );
    }

    #[test]
    fn static_families_swap_without_timing() {
        let swap = StaticSwap::new(StillFamily::BattleForm, "");
        assert_eq!(swap.texture_name(), "EroSurv_S1_2");
        let t = StaticSwap::new(StillFamily::SchoolT(4), "2");
        assert_eq!(t.texture_name(), "EroSurv_T4_2");
        assert_eq!(StillFamily::ALL.len(), 16);
    }

    #[test]
    fn frame_spurt_cycles_five_cells_at_the_interval() {
        let mut spurt = FrameSpurt::new(2);
        for _ in 0..10 {
            spurt.tick();
        }
        assert_eq!(spurt.current_cell(), 0, "5 cells x 2 ticks = full cycle");
        spurt.tick();
        spurt.tick();
        assert_eq!(spurt.current_cell(), 1);
    }

    // -- CG-7 letter-effect gates (MAP B-9/B-10) ---------------------------

    #[test]
    fn letter_effects_parse_source_tokens() {
        let fx = parse_letter_effects("yy1ty0ky2br1gc2");
        assert_eq!(fx.shake_yoko, Some(1));
        assert_eq!(fx.shake_tate, Some(0));
        assert_eq!(fx.shake_scale, Some(2));
        assert_eq!(fx.breathe, Some(1));
        // A code with no in-range digit takes no level (the
        // source's guard), and unknown letters are inert.
        assert!(parse_letter_effects("yy").is_empty());
        assert!(parse_letter_effects("yy5").is_empty());
        assert!(parse_letter_effects("zz9").is_empty());
        assert!(parse_letter_effects("").is_empty());
    }

    #[test]
    fn letter_motion_uses_source_tables() {
        // shake_yoko level 2: amp 0.012, freq 0.25 — at counter
        // 2*pi/0.25/4 the sine is 1, so offset_x is the amp.
        let fx = LetterEffects {
            shake_yoko: Some(2),
            ..Default::default()
        };
        let m = letter_motion(&fx, std::f64::consts::FRAC_PI_2 / 0.25, 0.0);
        assert!((m.offset_x - 0.012).abs() < 1e-9, "offset_x {}", m.offset_x);
        assert_eq!(m.offset_y, 0.0);
        assert_eq!(m.scale_x, 1.0);
        // breathe level 1 is driven by the shake TIMER, not the
        // frame counter: amp 0.015 at sine peak.
        let fx = LetterEffects {
            breathe: Some(1),
            ..Default::default()
        };
        let m = letter_motion(&fx, 0.0, std::f64::consts::FRAC_PI_2 / 0.07);
        assert!((m.scale_y - 1.015).abs() < 1e-9, "scale_y {}", m.scale_y);
        assert!((m.offset_y - 0.015 * 0.3).abs() < 1e-9);
        // No effects: identity motion.
        let m = letter_motion(&LetterEffects::default(), 10.0, 10.0);
        assert_eq!(
            m,
            LetterMotion {
                offset_x: 0.0,
                offset_y: 0.0,
                scale_x: 1.0,
                scale_y: 1.0
            }
        );
    }

    #[test]
    fn sequence_player_exposes_current_frame_effects() {
        let seq = parse_fadv_sequence("1|20yy2|2|20br1|LOOP:#0");
        let mut player = SequencePlayer::new(seq);
        assert_eq!(player.current_frame_effects(), "yy2");
        for _ in 0..20 {
            player.tick();
        }
        assert_eq!(player.current_frame_effects(), "br1");
    }
}
