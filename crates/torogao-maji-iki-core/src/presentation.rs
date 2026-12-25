//! Presentation systems (S4): the layer that drives each
//! phase's content on top of S2's phase machine — ADV,
//! classroom, and sex-room presentation, with text from the
//! S3 tables, poses/stills from the PartRig and still
//! modules, and audio cues per the S6 wiring.
//!
//! Shape, per the census: one scene, phases switched in
//! place (R4). `Adv` / `BoyADV` / `Fukidashi` are the ADV
//! layer (CSV-driven dialogue, speaker rigs, speech
//! balloons); `ClassRoom` is the classroom presentation;
//! `SexRoomSession` / `SexRoomRenderer` / `SexRoomViewContext`
//! are the sex-room presentation. The vestigial pair
//! (`SceneTransitionManager` / `TitleManager`) is excluded
//! by name — see [`crate::phase`]; nothing here loads a
//! scene.
//!
//! Every phase is completable, and completion is a defined
//! state per phase (see [`PresentationEngine::phase_complete`]),
//! so a scripted playthrough can prove reachability AND
//! completion for all six phases through recorded steps.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use crate::audio::{AudioCue, AudioEngine};
use crate::battle::{DungeonSpec, generate_floor};
use crate::characters::{CharacterProfile, CharacterRuntime};
use crate::data::{Lang, Tables};
use crate::mesh_parts::BodyTexture;
use crate::part_rig::{ComposedPart, FiredEvent, Pose, PoseRuntime};
use crate::phase::{Phase, PhaseMachine};
use crate::rng::GameRng;
use crate::stills::{SequencePlayer, StillFamily, StillSequence};

// ---------------------------------------------------------------------------
// Dialogue scripts (text via the S3 tables)
// ---------------------------------------------------------------------------

/// One presented line: speaker + text in the chosen language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub speaker: String,
    pub text: String,
}

/// The ADV scene script for one scene id: the Adv table's
/// rows for that id, in table order.
pub fn adv_scene(tables: &Tables, lang: Lang, scene_id: &str) -> Vec<Line> {
    tables
        .adv
        .iter()
        .filter(|row| row.id == scene_id)
        .map(|row| Line {
            speaker: row.speaker.get(lang).to_string(),
            text: row.text.get(lang).to_string(),
        })
        .collect()
}

/// The classroom/SADV script for one scene id: rows ordered
/// by line number, conversation slots in order, empty slots
/// skipped (a slot empty in the source is not a line).
pub fn sadv_scene(tables: &Tables, lang: Lang, scene_id: &str) -> Vec<Line> {
    let mut rows: Vec<&crate::data::SadvRow> =
        tables.sadv.iter().filter(|r| r.id == scene_id).collect();
    rows.sort_by_key(|r| r.line_no);
    let mut lines = Vec::new();
    for row in rows {
        for slot in &row.conv {
            let text = slot.get(lang);
            if !text.is_empty() {
                lines.push(Line {
                    speaker: String::new(),
                    text: text.to_string(),
                });
            }
        }
    }
    lines
}

/// The FADV script for one row id: the row's 12 dialogue
/// slots (A1..A4, B1..B4, C1..C4) in order, empty slots
/// skipped.
pub fn fadv_scene(tables: &Tables, lang: Lang, row_id: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    for row in tables.fadv.iter().filter(|r| r.id == row_id) {
        for slot in &row.lines {
            let text = slot.get(lang);
            if !text.is_empty() {
                lines.push(Line {
                    speaker: String::new(),
                    text: text.to_string(),
                });
            }
        }
    }
    lines
}

/// A line-by-line script player (the ADV advance rule: a
/// script is complete when its last line has been advanced
/// past; input advances lines, it never skips the script).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptPlayer {
    lines: Vec<Line>,
    pos: usize,
}

impl ScriptPlayer {
    pub fn new(lines: Vec<Line>) -> ScriptPlayer {
        ScriptPlayer { lines, pos: 0 }
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// The line on screen now (the Fukidashi balloon's
    /// content), or `None` when the script is finished.
    pub fn current(&self) -> Option<&Line> {
        self.lines.get(self.pos)
    }

    /// The current speaker (the balloon's owner).
    pub fn current_speaker(&self) -> Option<&str> {
        self.current().map(|l| l.speaker.as_str())
    }

    /// Advance one line. Returns false when the script just
    /// finished.
    pub fn advance(&mut self) -> bool {
        if self.pos < self.lines.len() {
            self.pos += 1;
        }
        self.pos < self.lines.len()
    }

    pub fn is_finished(&self) -> bool {
        self.pos >= self.lines.len()
    }

    pub fn lines_seen(&self) -> usize {
        self.pos.min(self.lines.len())
    }
}

// ---------------------------------------------------------------------------
// Sex-room session (SexRoomSession / Renderer / ViewContext)
// ---------------------------------------------------------------------------

/// The sex-room session: a pose runtime + the bound
/// character + the pose-level gauge/tank parameter blocks
/// (R5: title-specific reaction parameters, carried as
/// session data — never generalised into the sprite
/// tooling), the body-texture state, and the session's
/// effect flags (LoveMark / DropSeishi presentation facts).
pub struct SexRoomSession {
    runtime: PoseRuntime,
    character: CharacterRuntime,
    /// R5 gauge parameter block (pose-level data, milli).
    pub gauge_milli: i64,
    /// R5 tank parameter block (pose-level data, milli).
    pub tank_milli: i64,
    body_texture: BodyTexture,
    love_mark: bool,
    drop_seishi_count: u32,
    completed_reactions: u32,
}

impl SexRoomSession {
    pub fn new(pose: Pose, character: CharacterProfile) -> SexRoomSession {
        SexRoomSession {
            runtime: PoseRuntime::new(pose),
            character: CharacterRuntime::new(character),
            gauge_milli: 0,
            tank_milli: 0,
            body_texture: BodyTexture::EroSurv07_1,
            love_mark: false,
            drop_seishi_count: 0,
            completed_reactions: 0,
        }
    }

    pub fn runtime(&self) -> &PoseRuntime {
        &self.runtime
    }

    pub fn runtime_mut(&mut self) -> &mut PoseRuntime {
        &mut self.runtime
    }

    pub fn character(&self) -> &CharacterRuntime {
        &self.character
    }

    pub fn body_texture(&self) -> BodyTexture {
        self.body_texture
    }

    pub fn set_body_texture(&mut self, texture: BodyTexture) {
        self.body_texture = texture;
    }

    pub fn love_mark(&self) -> bool {
        self.love_mark
    }

    pub fn set_love_mark(&mut self, on: bool) {
        self.love_mark = on;
    }

    pub fn drop_seishi_count(&self) -> u32 {
        self.drop_seishi_count
    }

    /// Reactions that have played to completion (retired at
    /// u >= 1) in this session.
    pub fn completed_reactions(&self) -> u32 {
        self.completed_reactions
    }

    /// One session tick: advance the pose runtime; count
    /// retired reaction layers as completed; an event key
    /// whose param names a clip starts that clip (the
    /// event-track surface, A4); the character's X
    /// presentation governs while any reaction layer is
    /// active (the Q10 binding rule, characters module §2).
    pub fn tick(&mut self) -> Vec<FiredEvent> {
        let before: Vec<String> = self
            .runtime
            .active_clips()
            .iter()
            .map(|s| s.to_string())
            .collect();
        let fired = self.runtime.tick();
        for event in &fired {
            if self.runtime.pose().clip(&event.param).is_some()
                && !self.runtime.active_clips().contains(&event.param.as_str())
            {
                let _ = self.runtime.start_clip(&event.param);
            }
        }
        let after = self.runtime.active_clips();
        for name in &before {
            if !after.contains(&name.as_str()) {
                self.completed_reactions += 1;
            }
        }
        let any_active = !after.is_empty();
        self.character.set_alternate(any_active);
        fired
    }

    /// The composed part frame for this tick (the renderer's
    /// input), plus the character's current face/costume
    /// binding for the view context.
    pub fn evaluate(&self) -> BTreeMap<i64, ComposedPart> {
        self.runtime.evaluate()
    }
}

// ---------------------------------------------------------------------------
// Presentation effects (census presentation-effects line)
// ---------------------------------------------------------------------------

/// The shipped presentation effects, as phase-level state.
/// These are cue-level facts for the surface renderer; the
/// core carries which effects a phase runs, not pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentationEffect {
    Blur,
    Glitch,
    Scanline,
    VignetteNoise,
    LowRes,
    CameraCoverFit,
    EyeCatch,
    Opening,
}

/// The effects a phase presents with (build presentation
/// design over the census's effect list: the opening/eyecatch
/// pair belongs to the title flow; the cover-fit scaler is
/// global; the sex-room runs the noise/scanline grade).
pub fn effects_for_phase(phase: Phase) -> &'static [PresentationEffect] {
    use PresentationEffect::*;
    match phase {
        Phase::Title => &[EyeCatch, Opening, CameraCoverFit],
        Phase::Home => &[CameraCoverFit],
        Phase::FieldDungeon => &[CameraCoverFit, LowRes],
        Phase::Adv => &[CameraCoverFit],
        Phase::Classroom => &[CameraCoverFit],
        Phase::SexRoom => &[CameraCoverFit, Scanline, VignetteNoise],
    }
}

// ---------------------------------------------------------------------------
// Presentation effects — pixel realisations (cure CG-7)
// ---------------------------------------------------------------------------
//
// ADAPTATION, stated as such: the terminal programme's MAP §B
// (hatch ~/workspace/maji-iki-terminal-adaptation-20261219/MAP.md)
// is the specification of record for these realisations; this is
// the game build's own image-space implementation of that spec,
// not shared code with the terminal surface. The MAP's rulings
// carry over: every realisation is deterministic (seeded, never
// runtime-random — twin renders byte-identical), image-space
// (no shader stage exists in this build either), and cue-scoped
// (driven by `effects_for_phase`, the core's cue state table).
// Buffers are packed 0x00RRGGBB words — the player framebuffer's
// own format — row-major, `w * h` words.

/// The estate's deterministic RNG for effect seeds (xorshift32;
/// the same family the source's FrameSpurt uses, seed never 0).
struct FxRng(u32);

impl FxRng {
    fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
}

fn fx_unpack(px: u32) -> (u32, u32, u32) {
    ((px >> 16) & 0xff, (px >> 8) & 0xff, px & 0xff)
}

fn fx_pack(r: u32, g: u32, b: u32) -> u32 {
    (r.min(255) << 16) | (g.min(255) << 8) | b.min(255)
}

/// MAP B-1 (Blur, NATIVE): image-space box blur over the frame.
/// An animated radius in the source compiles to stepped radius
/// variants there; here the radius is the caller's parameter.
pub fn fx_blur(buf: &mut [u32], w: usize, h: usize, radius: usize) {
    if radius == 0 || w == 0 || h == 0 || buf.len() < w * h {
        return;
    }
    let src = buf.to_vec();
    for y in 0..h {
        for x in 0..w {
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            for dy in y.saturating_sub(radius)..=(y + radius).min(h - 1) {
                for dx in x.saturating_sub(radius)..=(x + radius).min(w - 1) {
                    let (pr, pg, pb) = fx_unpack(src[dy * w + dx]);
                    r += pr;
                    g += pg;
                    b += pb;
                    n += 1;
                }
            }
            buf[y * w + x] = fx_pack(r / n, g / n, b / n);
        }
    }
}

/// MAP B-2 (Glitch, NATIVE): seeded horizontal slice
/// displacement + channel split. Offsets are generated from
/// `seed` at apply time and are a pure function of it — a
/// glitch that differs between runs is a gate failure.
pub fn fx_glitch(buf: &mut [u32], w: usize, h: usize, seed: u32, max_shift: usize) {
    if w < 4 || h == 0 || buf.len() < w * h || max_shift == 0 {
        return;
    }
    let mut rng = FxRng(if seed == 0 { 1 } else { seed });
    let src = buf.to_vec();
    for y in 0..h {
        let r = rng.next();
        // Roughly one row in three is displaced; the rest pass.
        let shift = if r % 3 == 0 {
            ((r >> 8) as usize % (2 * max_shift + 1)) as i64 - max_shift as i64
        } else {
            0
        };
        let split = if r % 5 == 0 { 2i64 } else { 0 };
        for x in 0..w {
            let sx = (x as i64 - shift).rem_euclid(w as i64) as usize;
            let px = src[y * w + sx];
            if split != 0 {
                let rx = (x as i64 - split).rem_euclid(w as i64) as usize;
                let bx = (x as i64 + split).rem_euclid(w as i64) as usize;
                let (_, g, _) = fx_unpack(px);
                let (rr, _, _) = fx_unpack(src[y * w + rx]);
                let (_, _, bb) = fx_unpack(src[y * w + bx]);
                buf[y * w + x] = fx_pack(rr, g, bb);
            } else {
                buf[y * w + x] = px;
            }
        }
    }
}

/// MAP B-3 (Scanline, NATIVE): row-darkening mask baked into
/// the frame (the cue here is sprite-scoped in SexRoom, so the
/// mask travels with the frame). Odd rows are darkened by
/// `darken_milli` / 1000.
pub fn fx_scanline(buf: &mut [u32], w: usize, h: usize, darken_milli: u32) {
    if w == 0 || buf.len() < w * h {
        return;
    }
    let keep = 1000u32.saturating_sub(darken_milli.min(1000));
    for y in (1..h).step_by(2) {
        for x in 0..w {
            let (r, g, b) = fx_unpack(buf[y * w + x]);
            buf[y * w + x] = fx_pack(r * keep / 1000, g * keep / 1000, b * keep / 1000);
        }
    }
}

/// MAP B-4 (VignetteNoise, ADAPTED): radial darkening toward
/// the corners plus frozen-seed noise. The MAP's adaptation is
/// kept verbatim: the source's per-frame random noise becomes a
/// frozen noise field of the given seed — runtime-random noise
/// would break twin-render byte identity.
pub fn fx_vignette_noise(
    buf: &mut [u32],
    w: usize,
    h: usize,
    seed: u32,
    vignette_milli: u32,
    noise_milli: u32,
) {
    if w == 0 || h == 0 || buf.len() < w * h {
        return;
    }
    let mut rng = FxRng(if seed == 0 { 1 } else { seed });
    let cx = (w - 1) as f64 / 2.0;
    let cy = (h - 1) as f64 / 2.0;
    let max_d2 = cx * cx + cy * cy;
    for y in 0..h {
        for x in 0..w {
            let dx = x as f64 - cx;
            let dy = y as f64 - cy;
            let d2 = if max_d2 > 0.0 {
                (dx * dx + dy * dy) / max_d2
            } else {
                0.0
            };
            let vig = 1.0 - (vignette_milli as f64 / 1000.0) * d2;
            let noise = ((rng.next() % 2001) as f64 / 1000.0 - 1.0) * (noise_milli as f64 / 1000.0);
            let f = (vig + noise).clamp(0.0, 1.0);
            let (r, g, b) = fx_unpack(buf[y * w + x]);
            buf[y * w + x] = fx_pack(
                (r as f64 * f) as u32,
                (g as f64 * f) as u32,
                (b as f64 * f) as u32,
            );
        }
    }
}

/// MAP B-5 (LowResScaler, NATIVE): downscale by `factor` and
/// nearest-neighbour upscale back, baked into the frame — the
/// authored resolution drop as data in the pixels.
pub fn fx_low_res(buf: &mut [u32], w: usize, h: usize, factor: usize) {
    if factor < 2 || w == 0 || h == 0 || buf.len() < w * h {
        return;
    }
    let src = buf.to_vec();
    for y in 0..h {
        let sy = (y / factor * factor).min(h - 1);
        for x in 0..w {
            let sx = (x / factor * factor).min(w - 1);
            buf[y * w + x] = src[sy * w + sx];
        }
    }
}

/// MAP B-11 (Fades, ADAPTED — the visual arm): an alpha ramp
/// baked into the image data. Toward black by `milli` / 1000
/// (the surface composites over its own background, so a fade
/// to the phase colour is the caller's composition of this).
pub fn fx_fade_to_black(buf: &mut [u32], milli: u32) {
    let keep = 1000u32.saturating_sub(milli.min(1000));
    for px in buf.iter_mut() {
        let (r, g, b) = fx_unpack(*px);
        *px = fx_pack(r * keep / 1000, g * keep / 1000, b * keep / 1000);
    }
}

/// The EyeCatch card's flash frame (MAP B-7: content, realised
/// here as the card's opening flash): toward white by
/// `milli` / 1000.
pub fn fx_flash_to_white(buf: &mut [u32], milli: u32) {
    let m = milli.min(1000);
    for px in buf.iter_mut() {
        let (r, g, b) = fx_unpack(*px);
        *px = fx_pack(
            r + (255 - r) * m / 1000,
            g + (255 - g) * m / 1000,
            b + (255 - b) * m / 1000,
        );
    }
}

/// Apply one cued effect with the estate's default parameters.
/// CameraCoverFit is a placement policy, EyeCatch and Opening
/// are content (MAP B-6/B-7/B-8): they have no pixel arm here
/// and are realised by the player's placement/phase policy —
/// this function is a no-op for them, by name.
pub fn apply_presentation_effect(
    effect: PresentationEffect,
    buf: &mut [u32],
    w: usize,
    h: usize,
    seed: u32,
) {
    match effect {
        PresentationEffect::Blur => fx_blur(buf, w, h, 2),
        PresentationEffect::Glitch => fx_glitch(buf, w, h, seed, 6),
        PresentationEffect::Scanline => fx_scanline(buf, w, h, 350),
        PresentationEffect::VignetteNoise => fx_vignette_noise(buf, w, h, seed, 450, 90),
        PresentationEffect::LowRes => fx_low_res(buf, w, h, 3),
        PresentationEffect::CameraCoverFit
        | PresentationEffect::EyeCatch
        | PresentationEffect::Opening => {}
    }
}

/// The anonymous player id (CLaboId): a SHA-256 of the seed,
/// as the census describes the source's construction. Uses
/// the save module's verified SHA-256.
#[must_use]
pub fn anonymous_player_id(seed: &[u8]) -> String {
    crate::save::sha256_hex(seed)
}

// ---------------------------------------------------------------------------
// The presentation engine + the scripted playthrough steps
// ---------------------------------------------------------------------------

/// One recorded playthrough step. A playthrough is a
/// `Vec<Step>` applied in order — the same recorded-input
/// discipline as the S2 replay machinery, whose phase machine
/// and checksum this engine shares (the gate runs both).
pub enum Step {
    EnterPhase(Phase),
    AdvanceLine,
    /// Replace the ADV phase's script (campaign cure: the
    /// player sequences the full adopted script set, not the
    /// single scene the engine was constructed with). The
    /// new script starts at its first line.
    LoadAdvScript(Vec<Line>),
    /// Replace the classroom phase's script (same cure).
    LoadClassroomScript(Vec<Line>),
    Tick(u32),
    GenerateDungeon {
        seed: u32,
    },
    StartSexRoom {
        /// Boxed: a frozen pose document is far larger than
        /// every other step payload.
        pose: Box<Pose>,
        character: CharacterProfile,
    },
    TriggerReaction(String),
    SelectBoyClip(String),
    SelectEventTrack(String),
    PlayStill {
        family: StillFamily,
        sequence: StillSequence,
    },
    PlayBgm(String),
    PlaySystemSe(String),
    PlayVoiceSe(u32),
}

/// All six phases, in flow order (the gate's enumeration).
pub const PHASE_ORDER: [Phase; 6] = [
    Phase::Title,
    Phase::Home,
    Phase::FieldDungeon,
    Phase::Adv,
    Phase::Classroom,
    Phase::SexRoom,
];

/// A snapshot of what the presentation presents after a step.
#[derive(Clone, Debug, PartialEq)]
pub struct PresentationFrame {
    pub phase: Phase,
    pub line: Option<Line>,
    pub balloon_speaker: Option<String>,
    pub still_texture: Option<String>,
    /// The current still frame's AdvEffectUtil letter-effect
    /// suffix (shake/breathe tokens), empty when no still
    /// sequence is running. The surface realises these via
    /// `stills::letter_motion` (cure CG-7, MAP B-9/B-10).
    pub still_effects: String,
    pub parts: Option<BTreeMap<i64, ComposedPart>>,
    pub audio_cues: Vec<AudioCue>,
    pub events: Vec<FiredEvent>,
    pub phase_complete: bool,
}

/// The presentation engine: one owner for the phase machine,
/// the per-phase content players, the still player, the
/// sex-room session, and the audio engine (no singleton web,
/// X4 — the census's shape is not reproduced, its behaviour
/// is).
pub struct PresentationEngine {
    phase: PhaseMachine,
    adv: ScriptPlayer,
    classroom: ScriptPlayer,
    sex_room: Option<SexRoomSession>,
    still: Option<SequencePlayer>,
    still_family: StillFamily,
    audio: AudioEngine,
    dungeon_generated: bool,
    ticks_in_phase: u64,
    completed: BTreeSet<u8>,
    pending_cues: Vec<AudioCue>,
    pending_events: Vec<FiredEvent>,
}

impl PresentationEngine {
    /// An engine at the title phase, with the ADV and
    /// classroom scripts loaded from the S3 tables.
    pub fn new(adv_lines: Vec<Line>, classroom_lines: Vec<Line>) -> PresentationEngine {
        PresentationEngine {
            phase: PhaseMachine::new(),
            adv: ScriptPlayer::new(adv_lines),
            classroom: ScriptPlayer::new(classroom_lines),
            sex_room: None,
            still: None,
            still_family: StillFamily::Timed(1),
            audio: AudioEngine::default(),
            dungeon_generated: false,
            ticks_in_phase: 0,
            completed: BTreeSet::new(),
            pending_cues: Vec::new(),
            pending_events: Vec::new(),
        }
    }

    pub fn current_phase(&self) -> Phase {
        self.phase.current()
    }

    pub fn audio(&self) -> &AudioEngine {
        &self.audio
    }

    pub fn sex_room(&self) -> Option<&SexRoomSession> {
        self.sex_room.as_ref()
    }

    /// Whether `phase`'s completion condition currently
    /// holds. Completion is defined per phase:
    /// - Title / Home: entered and ticked at least once.
    /// - FieldDungeon: a floor has been generated.
    /// - Adv / Classroom: the phase's script ran to its end.
    /// - SexRoom: at least one reaction clip played to
    ///   completion in the session.
    pub fn phase_complete(&self, phase: Phase) -> bool {
        if self.completed.contains(&phase.id()) {
            return true;
        }
        match phase {
            Phase::Title | Phase::Home => self.phase.current() == phase && self.ticks_in_phase >= 1,
            Phase::FieldDungeon => self.dungeon_generated,
            Phase::Adv => self.adv.line_count() > 0 && self.adv.is_finished(),
            Phase::Classroom => self.classroom.line_count() > 0 && self.classroom.is_finished(),
            Phase::SexRoom => self
                .sex_room
                .as_ref()
                .is_some_and(|s| s.completed_reactions() >= 1),
        }
    }

    /// The phases completed so far in this run.
    pub fn completed_phases(&self) -> Vec<Phase> {
        PHASE_ORDER
            .iter()
            .copied()
            .filter(|p| self.completed.contains(&p.id()))
            .collect()
    }

    fn refresh_completion(&mut self) {
        for phase in PHASE_ORDER {
            if self.phase_complete(phase) {
                self.completed.insert(phase.id());
            }
        }
    }

    /// Apply one recorded step and return the frame it
    /// presents. Illegal phase transitions are errors (the
    /// machine is left unchanged, as S2 defines).
    pub fn apply(&mut self, step: Step) -> Result<PresentationFrame, String> {
        match step {
            Step::EnterPhase(to) => {
                self.phase
                    .transition(to)
                    .map_err(|e| format!("phase transition {:?} -> {:?} refused", e.from, e.to))?;
                self.ticks_in_phase = 0;
            }
            Step::AdvanceLine => match self.phase.current() {
                Phase::Adv => {
                    self.adv.advance();
                }
                Phase::Classroom => {
                    self.classroom.advance();
                }
                _ => return Err("AdvanceLine outside a dialogue phase".to_string()),
            },
            Step::LoadAdvScript(lines) => {
                self.adv = ScriptPlayer::new(lines);
            }
            Step::LoadClassroomScript(lines) => {
                self.classroom = ScriptPlayer::new(lines);
            }
            Step::Tick(n) => {
                for _ in 0..n {
                    self.ticks_in_phase += 1;
                    self.audio.tick();
                    if let Some(player) = &mut self.still {
                        player.tick();
                    }
                    if self.phase.current() == Phase::SexRoom {
                        if let Some(session) = &mut self.sex_room {
                            let fired = session.tick();
                            self.pending_events.extend(fired);
                        }
                    }
                }
            }
            Step::GenerateDungeon { seed } => {
                let mut rng = GameRng::new();
                rng.seed(seed);
                let _floor = generate_floor(
                    &mut rng,
                    &DungeonSpec {
                        floor: 1,
                        floor_max: 5,
                        map_length_min: 20,
                        map_length_max: 40,
                    },
                );
                self.dungeon_generated = true;
            }
            Step::StartSexRoom { pose, character } => {
                self.sex_room = Some(SexRoomSession::new(*pose, character));
            }
            Step::TriggerReaction(trigger) => {
                let session = self
                    .sex_room
                    .as_mut()
                    .ok_or_else(|| "no sex-room session".to_string())?;
                session.runtime_mut().trigger(&trigger)?;
            }
            Step::SelectBoyClip(name) => {
                let session = self
                    .sex_room
                    .as_mut()
                    .ok_or_else(|| "no sex-room session".to_string())?;
                session.runtime_mut().select_boy_clip(&name)?;
            }
            Step::SelectEventTrack(label) => {
                let session = self
                    .sex_room
                    .as_mut()
                    .ok_or_else(|| "no sex-room session".to_string())?;
                session.runtime_mut().select_event_track(&label)?;
            }
            Step::PlayStill { family, sequence } => {
                self.still_family = family;
                self.still = Some(SequencePlayer::new(sequence));
            }
            Step::PlayBgm(id) => {
                let cue = self.audio.play_bgm(&id);
                self.pending_cues.push(cue);
            }
            Step::PlaySystemSe(name) => {
                let cue = self.audio.play_system_se(&name);
                self.pending_cues.push(cue);
            }
            Step::PlayVoiceSe(id) => {
                let cue = self.audio.play_voice_se(id, 0, 1000);
                self.pending_cues.push(cue);
            }
        }
        self.refresh_completion();
        Ok(self.frame())
    }

    /// The current presentation frame (drains pending cues
    /// and events into the snapshot).
    pub fn frame(&mut self) -> PresentationFrame {
        let phase = self.phase.current();
        let (line, balloon_speaker) = match phase {
            Phase::Adv => (
                self.adv.current().cloned(),
                self.adv.current_speaker().map(str::to_string),
            ),
            Phase::Classroom => (self.classroom.current().cloned(), None),
            _ => (None, None),
        };
        let still_texture = self
            .still
            .as_ref()
            .and_then(|p| p.current_texture(self.still_family));
        let still_effects = self
            .still
            .as_ref()
            .map(|p| p.current_frame_effects().to_string())
            .unwrap_or_default();
        let parts = if phase == Phase::SexRoom {
            self.sex_room.as_ref().map(|s| s.evaluate())
        } else {
            None
        };
        PresentationFrame {
            phase,
            line,
            balloon_speaker,
            still_texture,
            still_effects,
            parts,
            audio_cues: std::mem::take(&mut self.pending_cues),
            events: std::mem::take(&mut self.pending_events),
            phase_complete: self.phase_complete(phase),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str) -> Line {
        Line {
            speaker: "話者".to_string(),
            text: text.to_string(),
        }
    }

    #[test]
    fn script_player_advances_to_completion() {
        let mut player = ScriptPlayer::new(vec![line("a"), line("b")]);
        assert_eq!(player.current().unwrap().text, "a");
        assert!(player.advance());
        assert!(!player.advance());
        assert!(player.is_finished());
        assert_eq!(player.lines_seen(), 2);
    }

    #[test]
    fn effects_cover_every_phase() {
        for phase in PHASE_ORDER {
            assert!(!effects_for_phase(phase).is_empty());
        }
        assert!(effects_for_phase(Phase::Title).contains(&PresentationEffect::EyeCatch));
    }

    #[test]
    fn anonymous_id_is_a_sha256_hex() {
        let id = anonymous_player_id(b"seed");
        assert_eq!(id.len(), 64);
        assert_eq!(id, anonymous_player_id(b"seed"));
        assert_ne!(id, anonymous_player_id(b"other"));
    }

    #[test]
    fn engine_walks_phases_and_completes_them() {
        let mut engine = PresentationEngine::new(vec![line("x")], vec![line("y")]);
        engine.apply(Step::Tick(1)).unwrap();
        assert!(engine.phase_complete(Phase::Title));
        engine.apply(Step::EnterPhase(Phase::Home)).unwrap();
        engine.apply(Step::Tick(1)).unwrap();
        engine.apply(Step::EnterPhase(Phase::Adv)).unwrap();
        engine.apply(Step::AdvanceLine).unwrap();
        assert!(engine.phase_complete(Phase::Adv));
        // Adv -> SexRoom is a legal step of the hub flow.
        engine.apply(Step::EnterPhase(Phase::SexRoom)).unwrap();
        assert_eq!(engine.current_phase(), Phase::SexRoom);
    }

    // -- CG-7 effect realisation gates -------------------------------------
    //
    // Per effect: the realisation renders measurably (mean
    // absolute per-channel difference vs the untreated frame
    // above the stated floor) and is deterministic (twin
    // applications byte-identical). The patterned frame is a
    // fixture: a gradient + checker so every effect class has
    // signal to act on.

    fn fx_fixture() -> (Vec<u32>, usize, usize) {
        let (w, h) = (64usize, 48usize);
        let mut buf = vec![0u32; w * h];
        for y in 0..h {
            for x in 0..w {
                let r = (x * 4) as u32;
                let g = (y * 5) as u32;
                let b = if (x / 4 + y / 4) % 2 == 0 { 200 } else { 40 };
                buf[y * w + x] = fx_pack(r, g, b);
            }
        }
        (buf, w, h)
    }

    fn fx_energy(a: &[u32], b: &[u32]) -> f64 {
        let mut total = 0u64;
        for (x, y) in a.iter().zip(b.iter()) {
            let (r1, g1, b1) = fx_unpack(*x);
            let (r2, g2, b2) = fx_unpack(*y);
            total += r1.abs_diff(r2) as u64 + g1.abs_diff(g2) as u64 + b1.abs_diff(b2) as u64;
        }
        total as f64 / (a.len() * 3) as f64
    }

    #[test]
    fn fx_each_effect_renders_measurably_and_deterministically() {
        let (base, w, h) = fx_fixture();
        for effect in [
            PresentationEffect::Blur,
            PresentationEffect::Glitch,
            PresentationEffect::Scanline,
            PresentationEffect::VignetteNoise,
            PresentationEffect::LowRes,
        ] {
            let mut a = base.clone();
            let mut b = base.clone();
            apply_presentation_effect(effect, &mut a, w, h, 0x5eed);
            apply_presentation_effect(effect, &mut b, w, h, 0x5eed);
            assert_eq!(a, b, "{effect:?} must be deterministic");
            let e = fx_energy(&base, &a);
            assert!(e > 1.0, "{effect:?} frame-diff energy {e} below floor 1.0");
        }
    }

    #[test]
    fn fx_fade_and_flash_are_bounded_ramps() {
        let (base, w, h) = fx_fixture();
        let mut faded = base.clone();
        fx_fade_to_black(&mut faded, 1000);
        assert!(faded.iter().all(|&px| px == 0));
        let mut half = base.clone();
        fx_fade_to_black(&mut half, 500);
        let e_half = fx_energy(&base, &half);
        assert!(e_half > 1.0 && e_half < fx_energy(&base, &faded));
        let mut flash = base.clone();
        fx_flash_to_white(&mut flash, 1000);
        assert!(flash.iter().all(|&px| px == 0x00ff_ffff));
        let _ = (w, h);
    }

    #[test]
    fn fx_scanline_energy_lives_in_odd_rows() {
        let (base, w, h) = fx_fixture();
        let mut a = base.clone();
        fx_scanline(&mut a, w, h, 350);
        for y in 0..h {
            let row_e = fx_energy(&base[y * w..(y + 1) * w], &a[y * w..(y + 1) * w]);
            if y % 2 == 0 {
                assert_eq!(row_e, 0.0, "even row {y} must be untouched");
            } else {
                assert!(row_e > 1.0, "odd row {y} must be darkened");
            }
        }
    }
}
