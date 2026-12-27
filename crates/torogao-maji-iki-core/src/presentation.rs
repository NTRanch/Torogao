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
    /// The KaikanMoji UI-text surface (MAP B-12), fired by
    /// the session's Kakimoji / KaikanReaction pose events.
    moji: MojiSurface,
    /// The DropSeishi drip (MAP B-12), driven while the
    /// session tank drains.
    drop: DropDrip,
    /// Ticks the tank drain has been running (the source's
    /// SeishiDropAnime counter shape: drain starts after
    /// 100, rate 1 + age/200).
    drain_age: u32,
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
            moji: MojiSurface::new(),
            drop: DropDrip::new(),
            drain_age: 0,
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
            // MAP B-12 session events (the source's
            // FireSexPoseEvent routing): a Kakimoji event
            // fires a KaikanMoji from the table its param
            // names (フェラ -> FeraMes, オホ -> OhoMes, else
            // AegiMes); a KaikanReaction fires one too
            // (kaikanActionADV: AegiMes2 on the high band,
            // AegiMes below it); a KaikanGain fills the
            // seieki tank the DropSeishi drain runs on.
            let band = (self.completed_reactions as i64).min(3);
            match event.kind {
                crate::part_rig::EVENT_KIND_KAKIMOJI => {
                    let table = match event.param.as_str() {
                        "フェラ" => &FERA_MES,
                        "オホ" => &OHO_MES,
                        _ => &AEGI_MES,
                    };
                    self.moji.fire_from_table(table, band, false);
                }
                crate::part_rig::EVENT_KIND_KAIKAN_REACTION => {
                    let table = if band >= 2 { &AEGI_MES2 } else { &AEGI_MES };
                    self.moji.fire_from_table(table, band, false);
                }
                crate::part_rig::EVENT_KIND_KAIKAN_GAIN => {
                    let amount: f64 = event.param.parse().unwrap_or(4.0);
                    self.tank_milli += (amount * 100.0) as i64;
                }
                _ => {}
            }
        }
        self.moji.tick();
        // The tank drain (Adv.UpdateSeishiTankDrain's
        // condition, the DropSeishi mechanism's driver):
        // while the tank is non-empty the drip runs and,
        // after 100 ticks, the tank drains at
        // (1 + age/200) units per tick (x10 in milli).
        if self.tank_milli > 0 {
            self.drop.view(true);
            self.drop.tick();
            self.drain_age += 1;
            if self.drain_age > 100 {
                let rate = (1 + self.drain_age as i64 / 200) * 10;
                self.tank_milli = (self.tank_milli - rate).max(0);
                if self.tank_milli == 0 {
                    self.drop_seishi_count += 1;
                }
            }
        } else {
            self.drop.view(false);
            self.drain_age = 0;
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

    /// The active KaikanMoji instances (MAP B-12).
    pub fn moji_views(&self) -> Vec<MojiView> {
        self.moji.views()
    }

    /// The DropSeishi drip state (MAP B-12).
    pub fn drop_view(&self) -> DropView {
        self.drop.view_state()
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

    /// Integer range, `lo..hi` (hi exclusive — the shape of
    /// Unity's `Random.Range(int, int)`, which the source's
    /// effect code uses throughout).
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        if hi <= lo {
            return lo;
        }
        lo + (self.next() as i64).rem_euclid(hi - lo)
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

// ---------------------------------------------------------------------------
// Session event surface — MAP B-12 (LoveMark / DropSeishi /
// KaikanMoji), realised 2026-12-27 (row-18 close lane)
// ---------------------------------------------------------------------------
//
// Original-side evidence (0.551 decompile, primo seat
// `coder14b-title-work-20261220/maji/recovered-0551/`):
//
// - KaikanMoji (`KaikanMoji.cs`): a vertical glyph stack —
//   up to 12 characters (MAX_CHARS), each drawn as one main
//   TextMesh plus 8 outline copies at the class's Offset
//   table, `moji_scale = 5`, per-character advance 1.0x
//   (0.7x for the 18 small kana in KoMoji), `…`/`ー` rotated
//   90 degrees. Text colour is the caller's: `C_purple2`
//   (255, 122, 210), or `C_yellow` (255, 255, 80) when the
//   call is an iku call. Two firing surfaces: the UI surface
//   (`UI.ActionKakimoji`, 3 slots, counter 30 ticks, scale
//   from `KakimojiAnimScale`) and the ADV menu surface
//   (6 slots, counter 300). The text itself is state-driven:
//   pose event keys of type Kakimoji and KaikanReaction
//   reactions pick from the BigChara tables AegiMes /
//   AegiMes2 / OhoMes / FeraMes (24 entries each, verbatim
//   below) at index `Random(0..6) + 6 * min(3, AcmeLv)`
//   (`Adv.ShowSexPoseEventKakimoji`, `Adv.kaikanActionADV`,
//   `BigChara.KaikanAction`).
// - LoveMark (`LoveMark.cs`): a pool of 40 heart marks.
//   `LoveStart(view_num, colour)` caps view_num at 6 and
//   activates idle marks at x = Random(-5..5)*12,
//   y = -20 - Random(0..4)*-10, scale 640*(4+min(view,4))/6,
//   speed Random(-10..10). `Loop()` rises each mark by
//   speed/100 per tick while speed itself increments by 1
//   per tick, brightness 1.3 + 0.3*sin(pi*(speed%100)/50)
//   times the base colour, retiring at y > 320. Callers:
//   `BigChara.KaikanAction` (kaikan hits) and `Chara` (an
//   enemy surviving a battle hit, colour C_red).
// - DropSeishi (`DropSeishi.cs`): a drip with the phase
//   machine Waiting -> Scaling -> Falling. View(true) sets
//   scale 0.3 and speed 300 + GameRng(0..30), wait
//   id*10 + floor(id/5)*100. Scaling relaxes scale toward
//   1.6x default by (scale*(speed-1) + 1.6*default)/speed
//   until scale >= 1.49x default; Falling drops pos by
//   0.01/tick to -3, then re-waits (unless the mode is
//   "end"). NOTE, from the same decompile: the DropSeishi
//   component itself has no caller in the shipped code
//   (a lone field declaration in Adv.cs) — the in-play drip
//   is Adv's seieki tank drain (`UpdateSeishiTankDrain`),
//   which runs while a tank is non-empty and no boy slot is
//   busy. The estate realises the class's own mechanism
//   (it is the named B-12 artefact) driven by the tank
//   drain's condition, and says so here rather than
//   silently substituting one for the other.
//
// Estate adaptations, named: the source's UnityEngine.Random
// and GameRng calls become the deterministic FxRng (the MAP
// B-4 rule: runtime-random is excluded); the session has no
// AcmeLv, so the moji table band rides the completed-
// reaction count capped at 3 (the source caps the AcmeLv
// factor at 3 for this index); KaikanGain event amounts
// fill the session tank at 100 milli per unit (the tank's
// own scale is estate session data, as S4 carried it).

/// KaikanMoji text colour for a normal call (`Cal.C_purple2`).
pub const MOJI_COLOUR_PURPLE2: [u8; 3] = [255, 122, 210];
/// KaikanMoji text colour for an iku call (`Cal.C_yellow`).
pub const MOJI_COLOUR_YELLOW: [u8; 3] = [255, 255, 80];
/// LoveMark base colour (`LoveMark.C_base` default).
pub const LOVE_COLOUR_BASE: [u8; 3] = [220, 160, 255];
/// LoveMark colour of the battle-hit caller (`Cal.C_red`).
pub const LOVE_COLOUR_RED: [u8; 3] = [248, 189, 208];

/// The BigChara moji tables, verbatim (BigChara.cs:552-580).
/// Index rule: `Random(0..6) + 6 * min(3, level)`.
pub const AEGI_MES: [&str; 24] = [
    "あっ♡",
    "んぁっ♡",
    "んっ♡",
    "アン♡",
    "ン♡",
    "ンッ♡",
    "あっ♡",
    "んぁっ♡",
    "んっ♡",
    "アン♡",
    "ン♡",
    "ンッ♡",
    "あっ♡",
    "んぁっ♡",
    "んっ♡",
    "アン♡",
    "ン♡",
    "ンッ♡",
    "あっ♡",
    "んぁっ♡",
    "んっ♡",
    "アン♡",
    "ン♡",
    "ンッ♡",
];
/// The iku-side table (BigChara.cs, `AegiMes2`).
pub const AEGI_MES2: [&str; 24] = [
    "イク♡",
    "イクッ♡",
    "イク♡",
    "イクッ♡",
    "イク♡",
    "イクッ♡",
    "イイ♡",
    "イクッ♡",
    "いくぅ♡",
    "イック♡",
    "イクイク♡",
    "クッ♡",
    "ダメ♡",
    "イック♡",
    "やめ♡",
    "だめッ♡",
    "もぉ♡",
    "いやぁッ♡",
    "またイク♡",
    "もうッ♡",
    "やめぇ♡",
    "だめぇッ♡",
    "んあぁ♡",
    "イクッ♡",
];
/// The oho table (BigChara.cs, `OhoMes`).
pub const OHO_MES: [&str; 24] = [
    "オッ♡",
    "オホ♡",
    "オォ♡",
    "ンオッ♡",
    "オホォ♡",
    "ォホ♡",
    "オホッ♡",
    "オォォ♡",
    "ンオホ♡",
    "オッオッ♡",
    "ォオォ♡",
    "オホォッ♡",
    "オホォォ♡",
    "ンオォォ♡",
    "オッホ♡",
    "ォホォォ♡",
    "オホオホ♡",
    "ンォホッ♡",
    "オホォォォ♡",
    "ンッオォォ♡",
    "オホッホ♡",
    "ォオォォォ♡",
    "オホオホォ♡",
    "ンォホォッ♡",
];
/// The fera table (BigChara.cs, `FeraMes`).
pub const FERA_MES: [&str; 24] = [
    "んっ♡",
    "んむ♡",
    "んふ♡",
    "んっ♡",
    "んぅ♡",
    "んぐ♡",
    "んぐっ♡",
    "んじゅ♡",
    "んぷ♡",
    "じゅる♡",
    "んむっ♡",
    "んぐぅ♡",
    "んぐぐ♡",
    "じゅぽ♡",
    "んぼっ♡",
    "ぐぽ♡",
    "じゅるっ♡",
    "んぐぅっ♡",
    "んぐぐぅ♡",
    "じゅぽっ♡",
    "んぼぼ♡",
    "ぐぽぐぽ♡",
    "じゅるるっ♡",
    "んぐううっ♡",
];

/// One active KaikanMoji instance, as the surface draws it:
/// the text, its colour, and the animation state the player
/// needs (slot, position in source units, scale in milli
/// from `KakimojiAnimScale`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MojiView {
    pub text: String,
    pub colour: [u8; 3],
    pub slot: usize,
    pub x: i64,
    pub y: i64,
    pub scale_milli: i64,
}

/// `UI.KakimojiAnimScale(counter)`: (800 + (counter > 10 ?
/// sin(pi*(counter-10)/100)*200 : 0)) / 200, in milli.
fn kakimoji_anim_scale_milli(counter: u32) -> i64 {
    let extra = if counter > 10 {
        ((counter - 10) as f64 * std::f64::consts::PI / 100.0).sin() * 200.0
    } else {
        0.0
    };
    ((800.0 + extra) / 200.0 * 1000.0) as i64
}

struct ActiveMoji {
    text: String,
    iku: bool,
    counter: u32,
    x: i64,
    y: i64,
}

/// The UI-side KaikanMoji surface (3 slots, 30-tick life —
/// `UI.ActionKakimoji` / `UI.Loop`). Deterministic: the
/// source's Random slot/position/index picks ride FxRng.
pub struct MojiSurface {
    slots: [Option<ActiveMoji>; 3],
    rng: FxRng,
}

impl Default for MojiSurface {
    fn default() -> Self {
        Self::new()
    }
}

impl MojiSurface {
    pub fn new() -> MojiSurface {
        MojiSurface {
            slots: [None, None, None],
            rng: FxRng(0x4b41_4b49),
        }
    }

    /// Fire one moji (the source picks a free slot at
    /// random, retrying; the estate takes the first free
    /// slot in the same random start order). `band` is the
    /// level band 0..=3 of the source's index rule.
    pub fn fire(&mut self, text: &str, iku: bool) {
        let start = self.rng.range(0, 3) as usize;
        for k in 0..3 {
            let slot = (start + k) % 3;
            if self.slots[slot].is_none() {
                let sign = self.rng.range(0, 2) * 2 - 1;
                let x = (self.rng.range(0, 2) * 20 + 10) * sign;
                let y = 100 + self.rng.range(-5, 5) * 3;
                self.slots[slot] = Some(ActiveMoji {
                    text: text.to_string(),
                    iku,
                    counter: 30,
                    x,
                    y,
                });
                return;
            }
        }
    }

    /// Pick a table entry by the source's index rule and
    /// fire it: `Random(0..6) + 6 * min(3, band)`.
    pub fn fire_from_table(&mut self, table: &[&str; 24], band: i64, iku: bool) {
        let idx = (self.rng.range(0, 6) + 6 * band.clamp(0, 3)) as usize;
        let text = table[idx.min(23)];
        self.fire(text, iku);
    }

    pub fn tick(&mut self) {
        for slot in self.slots.iter_mut() {
            if let Some(m) = slot {
                m.counter = m.counter.saturating_sub(1);
                if m.counter == 0 {
                    *slot = None;
                }
            }
        }
    }

    pub fn views(&self) -> Vec<MojiView> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(slot, m)| {
                m.as_ref().map(|m| MojiView {
                    text: m.text.clone(),
                    colour: if m.iku {
                        MOJI_COLOUR_YELLOW
                    } else {
                        MOJI_COLOUR_PURPLE2
                    },
                    slot,
                    x: m.x,
                    y: m.y,
                    scale_milli: kakimoji_anim_scale_milli(m.counter),
                })
            })
            .collect()
    }

    pub fn active_count(&self) -> usize {
        self.slots.iter().filter(|s| s.is_some()).count()
    }
}

/// One active LoveMark, as the surface draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoveMarkView {
    pub x: i64,
    pub y_milli: i64,
    pub scale_milli: i64,
    pub brightness_milli: i64,
    pub colour: [u8; 3],
}

struct LoveMark {
    active: bool,
    x: i64,
    y_milli: i64,
    speed: i64,
    scale_milli: i64,
    colour: [u8; 3],
}

/// The LoveMark pool (40 marks, `LoveMark.cs`). UI-level
/// state, as in the source (`UI.LoveMark`).
pub struct LoveMarks {
    marks: Vec<LoveMark>,
    rng: FxRng,
}

impl Default for LoveMarks {
    fn default() -> Self {
        Self::new()
    }
}

impl LoveMarks {
    pub fn new() -> LoveMarks {
        LoveMarks {
            marks: (0..40)
                .map(|_| LoveMark {
                    active: false,
                    x: 0,
                    y_milli: 0,
                    speed: 0,
                    scale_milli: 0,
                    colour: LOVE_COLOUR_BASE,
                })
                .collect(),
            rng: FxRng(0x10FE),
        }
    }

    /// `LoveStart(view_num, colour)`: view_num caps at 6
    /// (LOVE_VIEW_MAX); the size factor caps at 4
    /// (LOVE_SIZE_CAP).
    pub fn love_start(&mut self, view_num: i64, colour: [u8; 3]) {
        let mut view = view_num.min(6);
        // The source's scale factor (4 + min(view, 4)) / 6
        // over the 640-unit prefab, in milli.
        let scale_milli = (4 + view_num.min(4)) * 1000 / 6;
        for i in 0..self.marks.len() {
            if view <= 0 {
                break;
            }
            if !self.marks[i].active {
                let x = self.rng.range(-5, 5) * 12;
                let y = -20 - self.rng.range(0, 4) * -10;
                let speed = self.rng.range(-10, 10);
                self.marks[i] = LoveMark {
                    active: true,
                    x,
                    y_milli: y * 1000,
                    speed,
                    scale_milli,
                    colour,
                };
                view -= 1;
            }
        }
    }

    /// `LoveMark.Loop()`: rise by speed/100, speed += 1 per
    /// tick, retire above y = 320.
    pub fn tick(&mut self) {
        for m in self.marks.iter_mut() {
            if m.active {
                m.y_milli += m.speed * 10;
                m.speed += 1;
                if m.y_milli > 320_000 {
                    m.active = false;
                }
            }
        }
    }

    pub fn views(&self) -> Vec<LoveMarkView> {
        self.marks
            .iter()
            .filter(|m| m.active)
            .map(|m| LoveMarkView {
                x: m.x,
                y_milli: m.y_milli,
                scale_milli: m.scale_milli,
                brightness_milli: (1300.0
                    + 300.0 * ((m.speed % 100) as f64 * std::f64::consts::PI / 50.0).sin())
                    as i64,
                colour: m.colour,
            })
            .collect()
    }

    pub fn active_count(&self) -> usize {
        self.marks.iter().filter(|m| m.active).count()
    }
}

/// The DropSeishi drip, as the surface draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DropView {
    pub visible: bool,
    pub scale_milli: i64,
    pub fall_milli: i64,
}

/// The drip's internal scale unit: micro (1e-6 of the
/// source's unit scale). The source's relaxation is float
/// math; at milli resolution the integer step
/// (1600 - scale) / speed truncates to zero below the
/// 1.49 gate and the drip would never fall — micro
/// resolution keeps the step alive, as the float does.
const DROP_SCALE_MICRO: i64 = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DropPhase {
    Idle,
    Waiting,
    Scaling,
    Falling,
}

/// The DropSeishi phase machine (`DropSeishi.cs`, id 0:
/// wait = 0*10 + floor(0/5)*100 = 0). Speed and re-wait
/// ride FxRng where the source uses GameRng.
pub struct DropDrip {
    phase: DropPhase,
    scale_micro: i64,
    pos_milli: i64,
    speed: i64,
    wait: i64,
    rng: FxRng,
}

impl Default for DropDrip {
    fn default() -> Self {
        Self::new()
    }
}

impl DropDrip {
    pub fn new() -> DropDrip {
        DropDrip {
            phase: DropPhase::Idle,
            scale_micro: 1000 * DROP_SCALE_MICRO,
            pos_milli: 0,
            speed: 300,
            wait: 0,
            rng: FxRng(0xD210),
        }
    }

    /// `View(view)`: turning on enters Waiting at scale 0.3
    /// with speed 300 + Range(0..30); turning off idles.
    pub fn view(&mut self, on: bool) {
        if on && self.phase == DropPhase::Idle {
            self.phase = DropPhase::Waiting;
            self.scale_micro = 300 * DROP_SCALE_MICRO;
            self.pos_milli = 0;
            self.speed = 300 + self.rng.range(0, 30);
            self.wait = 0;
        } else if !on {
            self.phase = DropPhase::Idle;
        }
    }

    /// `Loop("start", ..)` — the estate drives the drip in
    /// start mode while its tank condition holds.
    pub fn tick(&mut self) {
        match self.phase {
            DropPhase::Idle => {}
            DropPhase::Waiting => {
                self.wait -= 1;
                if self.wait <= 0 {
                    self.phase = DropPhase::Scaling;
                }
            }
            DropPhase::Scaling => {
                self.scale_micro =
                    (self.scale_micro * (self.speed - 1) + 1600 * DROP_SCALE_MICRO) / self.speed;
                if self.scale_micro >= 1490 * DROP_SCALE_MICRO {
                    self.phase = DropPhase::Falling;
                }
            }
            DropPhase::Falling => {
                if self.pos_milli < -3000 {
                    self.scale_micro = 0;
                    self.pos_milli = 0;
                    self.speed = 300 + self.rng.range(0, 30);
                    self.wait = self.rng.range(0, 30);
                    self.phase = DropPhase::Waiting;
                } else {
                    self.pos_milli -= 10;
                }
            }
        }
    }

    pub fn view_state(&self) -> DropView {
        DropView {
            visible: matches!(self.phase, DropPhase::Scaling | DropPhase::Falling),
            scale_milli: self.scale_micro / DROP_SCALE_MICRO,
            fall_milli: self.pos_milli,
        }
    }
}

// ---------------------------------------------------------------------------
// Blur / Glitch cue data (row-18 close lane, 2026-12-27)
// ---------------------------------------------------------------------------
//
// Where the original cues them (0.551 decompile evidence):
//
// - Blur, ADV surface: `Adv.BgBlur` (`AdvBgBlur.cs`) drives
//   a camera `BlurEffect` (blurSize 0..12, downsample 1,
//   iterations 2). Every ADV tick it steps `now` toward the
//   target by STEP 0.1 (`BgBlur.Tick`, Adv.cs:5917). The
//   target is the playing row's own `#N` suffix in the Adv
//   row's FADV-clip cell (`AdvFadvClip.SplitRowCell`, col 8)
//   when present, else the active FADV clip's stage value
//   (`AdvFadvClip.StageBgBlur` = `Cal.GetFadvBgBlur`, the
//   Fadv_csv 背景ボカシ column 69, clamped 0..12).
// - Blur, menu surface: `UI.SetSchoolBlur` ramps the school
//   backdrop's `_BlurSize` to 1 on menu targets (title,
//   setup, common menu, ...) at 0.03/tick — a second,
//   independent cue of the same effect class.
// - Glitch: `UI.SetCharaCameraEffectOn` enables the camera
//   GlitchEffect (with Scanline and VignetteNoise, the trio
//   is switched together) at intensity defaults 0.3 /
//   frequency 0.15 (`GlitchEffect.cs`). Its caller is
//   `MenuSubChara`'s FADV presentation: when the current
//   FADV row's ノイズ column (Fadv_csv col 15) is 1 and the
//   scene stage level is below the cursor cloth threshold
//   (`Cal.GetCursorClothThreshold`, default 99), unless
//   lightweight mode is on; `Inmon_Lv >= 5` forces the trio
//   off (`UI.Loop`). 453 of the 772 FADV data rows carry
//   noise = 1, including every row of scenes 9108/9109/9110.
//
// The cue data of record ships as `data/fadv_effects.csv`
// (extracted from the decoded Fadv_csv / Adv_csv TextAssets
// in Bank 1, the SoundData pattern): per-row noise flags,
// per-row stage blur, the ADV scenes' linked FADV scenes,
// and the ADV rows' own `#N` blur cues.

/// The parsed FADV/ADV effect cue data of record.
pub struct FadvEffectData {
    /// Total FADV data rows in the source table (772).
    pub fadv_data_rows: usize,
    /// Data-row indices whose noise column is 1.
    pub noise_rows: std::collections::BTreeSet<usize>,
    /// (scene, data row) -> stage bg-blur value (0..12).
    pub stage_blur: std::collections::BTreeMap<(String, usize), i64>,
    /// FADV scenes whose every row carries noise = 1.
    pub all_noise_scenes: Vec<String>,
    /// ADV scene -> its linked FADV scene (from the row
    /// cells' `9109:` / `9110:` prefixes).
    pub adv_link: std::collections::BTreeMap<String, String>,
    /// (ADV scene, line ordinal) -> row bg-blur (`#N`).
    pub adv_row_blur: std::collections::BTreeMap<(String, usize), i64>,
}

fn parse_fadv_effect_data(text: &str) -> Result<FadvEffectData, String> {
    let mut data = FadvEffectData {
        fadv_data_rows: 0,
        noise_rows: std::collections::BTreeSet::new(),
        stage_blur: std::collections::BTreeMap::new(),
        all_noise_scenes: Vec::new(),
        adv_link: std::collections::BTreeMap::new(),
        adv_row_blur: std::collections::BTreeMap::new(),
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| format!("fadv effect data line has no '=': {line}"))?;
        match key {
            "fadv_data_rows" => {
                data.fadv_data_rows = value.parse().map_err(|_| "bad fadv_data_rows")?;
            }
            "fadv_noise_count" => {
                let want: usize = value.parse().map_err(|_| "bad fadv_noise_count")?;
                let _ = want;
            }
            "fadv_noise_rows" => {
                for part in value.split(',').filter(|s| !s.is_empty()) {
                    data.noise_rows
                        .insert(part.parse().map_err(|_| "bad noise row")?);
                }
            }
            "stage_blur" => {
                let parts: Vec<&str> = value.split(',').collect();
                if parts.len() != 3 {
                    return Err(format!("bad stage_blur line: {line}"));
                }
                data.stage_blur.insert(
                    (
                        parts[0].to_string(),
                        parts[1].parse().map_err(|_| "bad stage_blur row")?,
                    ),
                    parts[2].parse().map_err(|_| "bad stage_blur value")?,
                );
            }
            "all_noise_scenes" => {
                data.all_noise_scenes = value
                    .split(',')
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            "adv_link" => {
                let (scene, fadv) = value
                    .split_once(',')
                    .ok_or_else(|| "bad adv_link".to_string())?;
                data.adv_link.insert(scene.to_string(), fadv.to_string());
            }
            "adv_row_blur" => {
                let parts: Vec<&str> = value.split(',').collect();
                if parts.len() != 3 {
                    return Err(format!("bad adv_row_blur line: {line}"));
                }
                data.adv_row_blur.insert(
                    (
                        parts[0].to_string(),
                        parts[1].parse().map_err(|_| "bad adv_row_blur ordinal")?,
                    ),
                    parts[2].parse().map_err(|_| "bad adv_row_blur value")?,
                );
            }
            other => return Err(format!("unknown fadv effect data key {other}")),
        }
    }
    Ok(data)
}

/// The cue data of record, parsed once.
pub fn fadv_effect_data() -> &'static FadvEffectData {
    static DATA: std::sync::OnceLock<FadvEffectData> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        parse_fadv_effect_data(include_str!("../data/fadv_effects.csv"))
            .expect("fadv_effects.csv is a tracked data file and must parse")
    })
}

/// The ADV row's own bg-blur cue for (scene, line ordinal),
/// 0 when the row carries no `#N` suffix.
pub fn adv_row_blur(scene: &str, line_ordinal: usize) -> i64 {
    fadv_effect_data()
        .adv_row_blur
        .get(&(scene.to_string(), line_ordinal))
        .copied()
        .unwrap_or(0)
}

/// Whether the chara-camera effect trio (Glitch + Scanline +
/// VignetteNoise) is on for an ADV scene: the scene's linked
/// FADV scene is an all-noise scene, and the source's gates
/// pass (stage level below the cloth threshold — the
/// estate's scenes carry no menu cursor, so the threshold
/// takes its source default 99 — and Inmon_Lv below 5).
pub fn adv_chara_camera_fx(scene: &str, inmon_lv: i64) -> bool {
    if inmon_lv >= 5 {
        return false;
    }
    let data = fadv_effect_data();
    match data.adv_link.get(scene) {
        Some(fadv) => data.all_noise_scenes.iter().any(|s| s == fadv),
        None => false,
    }
}

/// The ADV background-blur ramp (`AdvBgBlur.cs`): STEP 0.1
/// per tick toward the target, clamped 0..12 (milli here).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BgBlur {
    now_milli: i64,
    target_milli: i64,
}

impl BgBlur {
    pub fn new() -> BgBlur {
        BgBlur::default()
    }

    pub fn tick(&mut self, new_target: i64) {
        self.target_milli = new_target.clamp(0, 12) * 1000;
        if self.now_milli < self.target_milli {
            self.now_milli = (self.now_milli + 100).min(self.target_milli);
        } else if self.now_milli > self.target_milli {
            self.now_milli = (self.now_milli - 100).max(self.target_milli);
        }
    }

    pub fn reset(&mut self) {
        self.target_milli = 0;
        self.now_milli = 0;
    }

    pub fn now_milli(&self) -> i64 {
        self.now_milli
    }

    pub fn target_milli(&self) -> i64 {
        self.target_milli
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
    /// new script starts at its first line. The scene id
    /// rides along: the ADV effect cues (row bg-blur, the
    /// chara-camera trio) are keyed by scene.
    LoadAdvScript {
        id: String,
        lines: Vec<Line>,
    },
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
    /// The current ADV line's ordinal within its scene
    /// (the bg-blur cue key), when in the ADV phase.
    pub line_index: Option<usize>,
    /// Active KaikanMoji UI-text instances (MAP B-12),
    /// from the sex-room session.
    pub moji: Vec<MojiView>,
    /// Active LoveMark hearts (MAP B-12), UI-level.
    pub love_marks: Vec<LoveMarkView>,
    /// The DropSeishi drip state (MAP B-12), when a
    /// sex-room session exists.
    pub drop: Option<DropView>,
    /// The ADV background-blur level, milli (0..12000).
    pub bg_blur_milli: i64,
    /// The chara-camera effect trio (Glitch + Scanline +
    /// VignetteNoise) is cued for the current ADV scene.
    pub chara_camera_fx: bool,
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
    /// The LoveMark pool (MAP B-12): UI-level in the
    /// source, engine-level here.
    love: LoveMarks,
    /// The ADV scene currently loaded (the cue key).
    adv_scene_id: String,
    /// The ADV background-blur ramp (AdvBgBlur).
    bg_blur: BgBlur,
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
            love: LoveMarks::new(),
            adv_scene_id: String::new(),
            bg_blur: BgBlur::new(),
        }
    }

    /// Fire LoveMarks (MAP B-12): the battle-hit caller of
    /// record is `Chara` (an enemy surviving a hit, colour
    /// C_red); the player calls this on a fired hand while
    /// its battle is not over.
    pub fn love_start(&mut self, view_num: i64, colour: [u8; 3]) {
        self.love.love_start(view_num, colour);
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
            Step::LoadAdvScript { id, lines } => {
                self.adv = ScriptPlayer::new(lines);
                self.adv_scene_id = id;
                self.bg_blur.reset();
            }
            Step::LoadClassroomScript(lines) => {
                self.classroom = ScriptPlayer::new(lines);
            }
            Step::Tick(n) => {
                for _ in 0..n {
                    self.ticks_in_phase += 1;
                    self.audio.tick();
                    self.love.tick();
                    if self.phase.current() == Phase::Adv {
                        let target = adv_row_blur(&self.adv_scene_id, self.adv.lines_seen());
                        self.bg_blur.tick(target);
                    } else if self.bg_blur.now_milli() != 0 {
                        self.bg_blur.reset();
                    }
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
            line_index: if phase == Phase::Adv {
                Some(self.adv.lines_seen())
            } else {
                None
            },
            moji: self
                .sex_room
                .as_ref()
                .map(|s| s.moji_views())
                .unwrap_or_default(),
            love_marks: self.love.views(),
            drop: self.sex_room.as_ref().map(|s| s.drop_view()),
            bg_blur_milli: self.bg_blur.now_milli(),
            chara_camera_fx: phase == Phase::Adv && adv_chara_camera_fx(&self.adv_scene_id, 0),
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

    // -- B-12 session-event gates (row-18 close lane) ----------------------

    #[test]
    fn b12_moji_tables_are_the_source_tables() {
        assert_eq!(AEGI_MES.len(), 24);
        assert_eq!(AEGI_MES2.len(), 24);
        assert_eq!(OHO_MES.len(), 24);
        assert_eq!(FERA_MES.len(), 24);
        assert_eq!(AEGI_MES[0], "あっ♡");
        assert_eq!(AEGI_MES2[10], "イクイク♡");
        assert_eq!(OHO_MES[17], "ンォホッ♡");
        assert_eq!(FERA_MES[23], "んぐううっ♡");
        assert_eq!(MOJI_COLOUR_PURPLE2, [255, 122, 210]);
        assert_eq!(MOJI_COLOUR_YELLOW, [255, 255, 80]);
    }

    #[test]
    fn b12_moji_surface_fires_lives_and_retires() {
        let mut surface = MojiSurface::new();
        surface.fire_from_table(&AEGI_MES, 0, false);
        assert_eq!(surface.active_count(), 1);
        let views = surface.views();
        assert_eq!(views.len(), 1);
        assert!(AEGI_MES[..6].contains(&views[0].text.as_str()));
        assert_eq!(views[0].colour, MOJI_COLOUR_PURPLE2);
        // KakimojiAnimScale at counter 29 (one tick in):
        // (800 + sin(pi*19/100)*200)/200 in milli.
        surface.tick();
        let v = surface.views();
        assert_eq!(v[0].scale_milli, kakimoji_anim_scale_milli(29));
        // Deterministic: a twin surface fires identically.
        let mut twin = MojiSurface::new();
        twin.fire_from_table(&AEGI_MES, 0, false);
        twin.tick();
        assert_eq!(twin.views(), v);
        // Life is 30 ticks: after 29 more the slot is free.
        for _ in 0..29 {
            surface.tick();
        }
        assert_eq!(surface.active_count(), 0);
        // Band rule: band 3 picks from entries 18..24.
        let mut high = MojiSurface::new();
        high.fire_from_table(&FERA_MES, 3, true);
        let hv = high.views();
        assert!(FERA_MES[18..].contains(&hv[0].text.as_str()));
        assert_eq!(hv[0].colour, MOJI_COLOUR_YELLOW);
    }

    #[test]
    fn b12_love_marks_cap_rise_and_retire() {
        let mut love = LoveMarks::new();
        love.love_start(40, LOVE_COLOUR_RED);
        // LOVE_VIEW_MAX caps the burst at 6.
        assert_eq!(love.active_count(), 6);
        let first = love.views();
        assert!(first.iter().all(|v| v.colour == LOVE_COLOUR_RED));
        // Scale: (4 + min(40, 4)) / 6 in milli = 1333.
        assert!(first.iter().all(|v| v.scale_milli == 1333));
        let y0: i64 = first.iter().map(|v| v.y_milli).sum();
        for _ in 0..50 {
            love.tick();
        }
        let later = love.views();
        let y1: i64 = later.iter().map(|v| v.y_milli).sum();
        assert!(y1 > y0, "marks rise: {y0} -> {y1}");
        // Every mark retires once it passes y = 320.
        for _ in 0..4000 {
            love.tick();
        }
        assert_eq!(love.active_count(), 0);
    }

    #[test]
    fn b12_drop_drip_exact_constants() {
        let mut drip = DropDrip::new();
        assert!(!drip.view_state().visible);
        drip.view(true);
        // Waiting with wait = 0 (id 0) steps to Scaling.
        drip.tick();
        assert_eq!(drip.view_state().scale_milli, 300);
        // First Scaling tick: (300*(speed-1) + 1600)/speed
        // with speed in 300..330 — recompute from the
        // state: scale must strictly relax toward 1600.
        drip.tick();
        let s1 = drip.view_state().scale_milli;
        assert!(s1 > 300 && s1 < 320, "first scaling step {s1}");
        assert!(drip.view_state().visible);
        // Scale reaches the 1.49x gate and falls to -3.
        let mut saw_fall = false;
        for _ in 0..200_000 {
            drip.tick();
            let v = drip.view_state();
            if v.fall_milli < 0 {
                saw_fall = true;
            }
            if saw_fall && v.fall_milli == 0 && !v.visible {
                break;
            }
        }
        assert!(saw_fall, "the drip must reach its Falling phase");
        drip.view(false);
        assert!(!drip.view_state().visible);
    }

    #[test]
    fn b12_fadv_cue_data_reconciles_with_the_source_tables() {
        let data = fadv_effect_data();
        assert_eq!(data.fadv_data_rows, 772);
        assert_eq!(data.noise_rows.len(), 453);
        assert!(data.noise_rows.contains(&0));
        assert_eq!(data.stage_blur.len(), 17);
        assert!(data.stage_blur.values().all(|v| (2..=4).contains(v)));
        assert_eq!(data.stage_blur[&("9109".to_string(), 535)], 4);
        assert_eq!(data.adv_row_blur.len(), 4);
        assert!(data.adv_row_blur.values().all(|v| *v == 4));
        assert_eq!(adv_row_blur("ADV 2400", 6), 4);
        assert_eq!(adv_row_blur("ADV 2400", 7), 4);
        assert_eq!(adv_row_blur("ADV 2400", 5), 0);
        assert_eq!(adv_row_blur("ADV 2450", 6), 4);
        assert!(adv_chara_camera_fx("ADV 2400", 0));
        assert!(adv_chara_camera_fx("ADV 2450", 0));
        assert!(!adv_chara_camera_fx("ADV 2400", 5));
        assert!(!adv_chara_camera_fx("ADV 9000", 0));
    }

    #[test]
    fn b12_bg_blur_ramps_at_the_source_step() {
        let mut engine = PresentationEngine::new(vec![line("x"); 36], vec![line("y")]);
        let lines: Vec<Line> = (0..36).map(|i| line(&format!("l{i}"))).collect();
        engine
            .apply(Step::LoadAdvScript {
                id: "ADV 2400".to_string(),
                lines,
            })
            .unwrap();
        engine.apply(Step::EnterPhase(Phase::Home)).unwrap();
        engine.apply(Step::EnterPhase(Phase::Adv)).unwrap();
        // Lines 0..6 carry no cue: the ramp stays at 0.
        for _ in 0..5 {
            engine.apply(Step::AdvanceLine).unwrap();
            engine.apply(Step::Tick(1)).unwrap();
        }
        engine.apply(Step::Tick(5)).unwrap();
        assert_eq!(engine.frame().bg_blur_milli, 0);
        assert!(engine.frame().chara_camera_fx);
        // Line 6 carries #4: target 4000, STEP 100/tick.
        engine.apply(Step::AdvanceLine).unwrap();
        engine.apply(Step::Tick(10)).unwrap();
        assert_eq!(engine.frame().bg_blur_milli, 1000);
        engine.apply(Step::Tick(30)).unwrap();
        assert_eq!(engine.frame().bg_blur_milli, 4000);
        // Line 8 carries no cue: the ramp falls at the
        // same step.
        engine.apply(Step::AdvanceLine).unwrap();
        engine.apply(Step::AdvanceLine).unwrap();
        engine.apply(Step::Tick(10)).unwrap();
        assert_eq!(engine.frame().bg_blur_milli, 3000);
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
