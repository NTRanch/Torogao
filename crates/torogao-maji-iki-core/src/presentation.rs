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
}
