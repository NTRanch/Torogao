//! torogao-scene-systems — generalized scene/interaction mechanism
//! families, ported for torogao in its own language.
//!
//! Each module carries one mechanism family generalized from an
//! Adult Games Week source game (Phase-3 lane P3-6, origin_lane
//! agw-review-20261201). Everything here is a pure function or a
//! small deterministic state machine over plain data, following
//! the torogao-jam-laws / torogao-combat pattern home: explicit
//! contracts, bounded work, no hidden behaviour, integer
//! arithmetic (milli-units, 1000 = 1.0) wherever a value is
//! counted so twin runs agree bit for bit. No engine integration
//! is wired here; hosts call these modules from their scene code.
//! Families that need live engine surgery (OS-global input hooks,
//! the real audio mixer, renderer camera feeds) land here as the
//! spec+data core with the host integration held — see the module
//! notes and the lane record.
//!
//! Content labels (Bloch §9): every family in this crate is
//! `nsfw`-labelled by origin. Mechanisms only: no source game's
//! assets, art, text, names, or code appear here.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

// ---------------------------------------------------------------------------
// F1 dual-meter interactive touch — Happy Ending Simulator [ADAPT]
// content_label: nsfw
// Hold two opposed meters (relaxation vs arousal) in balance using
// the character's visible feedback as the only gauge; per-zone
// consent/trust gate on escalation; fatigue degrades precision.
// ---------------------------------------------------------------------------
pub mod dual_meter_touch {
    use super::BTreeMap;

    /// The only gauge the player gets: a qualitative read derived
    /// from the meter gap, never the numbers themselves.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Feedback {
        Tense,
        Settling,
        Balanced,
        Overstimulated,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct DualMeter {
        pub relax_milli: i32,
        pub arousal_milli: i32,
        /// Practitioner fatigue 0..=1000; degrades input precision.
        pub fatigue_milli: i32,
        /// Half-width of the balance band around equal meters.
        pub band_milli: i32,
        pub trust: BTreeMap<String, i32>,
        /// Trust required per zone to escalate into it.
        pub zone_required: BTreeMap<String, i32>,
    }
    impl Default for DualMeter {
        fn default() -> Self {
            let mut zone_required = BTreeMap::new();
            zone_required.insert("shoulders".to_string(), 0);
            zone_required.insert("back".to_string(), 200);
            zone_required.insert("intimate".to_string(), 800);
            Self {
                relax_milli: 0,
                arousal_milli: 0,
                fatigue_milli: 0,
                band_milli: 150,
                trust: BTreeMap::new(),
                zone_required,
            }
        }
    }
    impl DualMeter {
        /// One touch: intensity splits between the meters by
        /// `lean_milli` (0 = all relaxation, 1000 = all arousal).
        /// Fatigue scales the applied intensity down and adds a
        /// deterministic wobble toward arousal (shaky hands).
        pub fn touch(&mut self, intensity_milli: i32, lean_milli: i32) {
            let precision = 1000 - self.fatigue_milli.clamp(0, 1000) / 2;
            let applied = intensity_milli.clamp(0, 1000) * precision / 1000;
            let lean = lean_milli.clamp(0, 1000) + self.fatigue_milli.clamp(0, 1000) / 10;
            let lean = lean.min(1000);
            self.arousal_milli = (self.arousal_milli + applied * lean / 1000).min(1000);
            self.relax_milli = (self.relax_milli + applied * (1000 - lean) / 1000).min(1000);
        }
        /// Meters decay toward rest each tick (relaxation holds
        /// longer than arousal).
        pub fn tick(&mut self) {
            self.relax_milli = (self.relax_milli - 5).max(0);
            self.arousal_milli = (self.arousal_milli - 12).max(0);
        }
        pub fn feedback(&self) -> Feedback {
            let gap = self.arousal_milli - self.relax_milli;
            if self.arousal_milli >= 950 && gap > self.band_milli {
                Feedback::Overstimulated
            } else if gap.abs() <= self.band_milli && self.relax_milli > 0 {
                Feedback::Balanced
            } else if gap > self.band_milli {
                Feedback::Tense
            } else {
                Feedback::Settling
            }
        }
        pub fn in_balance(&self) -> bool {
            self.feedback() == Feedback::Balanced
        }
        /// Escalation gate: fails closed without the zone's trust.
        pub fn escalate(&self, zone: &str) -> bool {
            let req = self.zone_required.get(zone).copied().unwrap_or(1000);
            self.trust.get(zone).copied().unwrap_or(0) >= req && self.in_balance()
        }
        pub fn earn_trust(&mut self, zone: &str, amount: i32) {
            let e = self.trust.entry(zone.to_string()).or_insert(0);
            *e = (*e + amount).clamp(0, 1000);
        }
    }
}

// ---------------------------------------------------------------------------
// F2 touch-reactive scene state — Do As I Say [ADAPT]
// content_label: nsfw
// Cumulative touch input as a scene-progression state machine
// with a player-timed finish control and an explicit
// interaction-state model.
// ---------------------------------------------------------------------------
pub mod touch_reactive {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub enum Stage {
        Idle,
        Warming,
        Engaged,
        Peak,
        Finished,
    }
    /// Data: cumulative-touch thresholds per stage boundary.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct TouchThresholds {
        pub warming: u64,
        pub engaged: u64,
        pub peak: u64,
    }
    impl Default for TouchThresholds {
        fn default() -> Self {
            Self {
                warming: 5,
                engaged: 20,
                peak: 50,
            }
        }
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct TouchScene {
        pub cumulative_touch: u64,
        pub stage: Option<Stage>, // None = Idle, kept explicit in state()
        pub finish_stage: Option<Stage>,
    }
    impl TouchScene {
        pub fn state(&self) -> Stage {
            self.stage.unwrap_or(Stage::Idle)
        }
        pub fn touch(&mut self, t: &TouchThresholds, count: u64) {
            if self.state() == Stage::Finished {
                return;
            }
            self.cumulative_touch += count;
            self.stage = Some(if self.cumulative_touch >= t.peak {
                Stage::Peak
            } else if self.cumulative_touch >= t.engaged {
                Stage::Engaged
            } else if self.cumulative_touch >= t.warming {
                Stage::Warming
            } else {
                Stage::Idle
            });
        }
        /// Player-timed finish: executable at any moment once the
        /// scene has warmed; the outcome records the stage it was
        /// timed at. Before Warming it fails closed.
        pub fn finish(&mut self) -> Option<Stage> {
            let s = self.state();
            if s == Stage::Idle || s == Stage::Finished {
                return None;
            }
            self.finish_stage = Some(s);
            self.stage = Some(Stage::Finished);
            Some(s)
        }
    }
}

// ---------------------------------------------------------------------------
// F3 knot-sequence reproduction — Hellbinder: Shibari Secrets [ADAPT]
// content_label: nsfw
// A precision input verb: the sequence is authored as data, the
// player executes it, success is graded by accuracy.
// ---------------------------------------------------------------------------
pub mod knot_sequence {
    /// One authored knot: an ordered list of step ids (data).
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct KnotDef {
        pub id: String,
        pub steps: Vec<String>,
        /// Minimum accuracy (milli) to count as bound.
        pub pass_milli: i32,
    }
    /// Grade an attempt: position-wise matches over the longer of
    /// authored/attempted length, so extra or missing steps cost.
    pub fn grade(def: &KnotDef, attempt: &[String]) -> i32 {
        let n = def.steps.len().max(attempt.len());
        if n == 0 {
            return 0;
        }
        let hits = def
            .steps
            .iter()
            .zip(attempt.iter())
            .filter(|(a, b)| a == b)
            .count();
        (hits as i32 * 1000) / n as i32
    }
    pub fn bound(def: &KnotDef, attempt: &[String]) -> bool {
        grade(def, attempt) >= def.pass_milli
    }
    /// Longest exact prefix — where the reproduction broke.
    pub fn first_break(def: &KnotDef, attempt: &[String]) -> usize {
        def.steps
            .iter()
            .zip(attempt.iter())
            .take_while(|(a, b)| a == b)
            .count()
    }
}

// ---------------------------------------------------------------------------
// F4 player-directed scene parameters — Tamer: King of Dinosaurs [ADAPT]
// content_label: nsfw
// Position/camera/lighting/pace as live player controls during a
// scene, over a respect-quest gate (not an affection counter).
// ---------------------------------------------------------------------------
pub mod directed_scene {
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct RespectGate {
        pub respect: i32,
        pub required: i32,
    }
    impl RespectGate {
        pub fn open(&self) -> bool {
            self.respect >= self.required
        }
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct SceneParams {
        pub position_idx: usize,
        pub camera_idx: usize,
        pub lighting_milli: i32,
        pub pace_milli: i32,
        pub positions: usize,
        pub cameras: usize,
    }
    impl Default for SceneParams {
        fn default() -> Self {
            Self {
                position_idx: 0,
                camera_idx: 0,
                lighting_milli: 500,
                pace_milli: 500,
                positions: 4,
                cameras: 3,
            }
        }
    }
    impl SceneParams {
        /// Every live control is gated: with the respect gate shut
        /// the setter fails closed and the params do not move.
        pub fn set_position(&mut self, g: &RespectGate, idx: usize) -> bool {
            if !g.open() || idx >= self.positions {
                return false;
            }
            self.position_idx = idx;
            true
        }
        pub fn set_camera(&mut self, g: &RespectGate, idx: usize) -> bool {
            if !g.open() || idx >= self.cameras {
                return false;
            }
            self.camera_idx = idx;
            true
        }
        pub fn set_lighting(&mut self, g: &RespectGate, milli: i32) -> bool {
            if !g.open() {
                return false;
            }
            self.lighting_milli = milli.clamp(0, 1000);
            true
        }
        pub fn set_pace(&mut self, g: &RespectGate, milli: i32) -> bool {
            if !g.open() {
                return false;
            }
            self.pace_milli = milli.clamp(100, 3000);
            true
        }
    }
}

// ---------------------------------------------------------------------------
// F5 scene-player controls — Shut Up and Dance (playback speed) +
// Inside Jennifer (in-scene variant toggle) [ADAPT]
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod scene_player {
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Player {
        pub duration_ms: u64,
        pub position_ms: u64,
        /// Playback speed in milli (1000 = 1.0x), bounded 250..=4000.
        pub speed_milli: i32,
        pub playing: bool,
    }
    impl Player {
        pub fn new(duration_ms: u64) -> Self {
            Self {
                duration_ms,
                position_ms: 0,
                speed_milli: 1000,
                playing: true,
            }
        }
        pub fn set_speed(&mut self, milli: i32) {
            self.speed_milli = milli.clamp(250, 4000);
        }
        /// Advance by a real dt; position moves by dt * speed and
        /// clamps at the end (playing stops there).
        pub fn advance(&mut self, dt_ms: u64) {
            if !self.playing {
                return;
            }
            let step = dt_ms * (self.speed_milli as u64) / 1000;
            self.position_ms = (self.position_ms + step).min(self.duration_ms);
            if self.position_ms >= self.duration_ms {
                self.playing = false;
            }
        }
    }
    /// One authored scene, multiple outfit/camera renders,
    /// switchable inside the player — never duplicated scene
    /// entries. Variants are data (render ids for one scene id).
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct VariantSet {
        pub scene_id: String,
        pub variants: Vec<String>,
        pub active: usize,
    }
    impl VariantSet {
        pub fn toggle(&mut self) -> &str {
            if !self.variants.is_empty() {
                self.active = (self.active + 1) % self.variants.len();
            }
            self.current()
        }
        pub fn set(&mut self, idx: usize) -> bool {
            if idx >= self.variants.len() {
                return false;
            }
            self.active = idx;
            true
        }
        pub fn current(&self) -> &str {
            self.variants
                .get(self.active)
                .map(|s| s.as_str())
                .unwrap_or("")
        }
    }
}

// ---------------------------------------------------------------------------
// F6 presentation gating family — Wings of Seduction (comfort
// mask) + The Entrepreneur (content intensity) + Wicked Island
// (toggle-gated defeat consequences) [ADAPT]
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod presentation_gates {
    use super::BTreeMap;

    /// Anytime comfort mask: one input swaps all adult
    /// presentation for a masked mode mid-run, no pause/menu.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct ComfortMask {
        pub masked: bool,
    }
    impl ComfortMask {
        pub fn toggle(&mut self) {
            self.masked = !self.masked;
        }
        /// What a presentation item renders as right now.
        pub fn render(&self, adult_item: bool) -> &'static str {
            if adult_item && self.masked {
                "masked"
            } else {
                "normal"
            }
        }
    }

    /// Content intensity: explicit <-> fade-to-black, story intact.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Intensity {
        #[default]
        Explicit,
        FadeToBlack,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum BeatRender {
        Show,
        Fade,
        Story,
    }
    pub fn render_beat(i: Intensity, is_adult: bool, is_story: bool) -> BeatRender {
        if is_story {
            return BeatRender::Story;
        } // story beats always pass
        match (i, is_adult) {
            (Intensity::FadeToBlack, true) => BeatRender::Fade,
            _ => BeatRender::Show,
        }
    }

    /// Toggle-gated defeat-consequence state machine: each
    /// consequence class is an independent opt-in toggle
    /// (defaulting separately, all off unless authored on);
    /// branches are content gates, never forced scenes. With no
    /// class enabled a defeat is the standard loss.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct DefeatConsequences {
        pub toggles: BTreeMap<String, bool>,
        /// Priority order of classes, authored as data.
        pub priority: Vec<String>,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum DefeatOutcome {
        StandardLoss,
        Branch(String),
    }
    impl DefeatConsequences {
        pub fn on_defeat(&self) -> DefeatOutcome {
            for class in &self.priority {
                if self.toggles.get(class).copied().unwrap_or(false) {
                    return DefeatOutcome::Branch(class.clone());
                }
            }
            DefeatOutcome::StandardLoss
        }
        pub fn set_toggle(&mut self, class: &str, on: bool) {
            self.toggles.insert(class.to_string(), on);
        }
    }
}

// ---------------------------------------------------------------------------
// F7 staging/authoring family — Anthro Heat (pose presets) +
// Wild Life (sandbox staging over frozen clips) + Captain
// Hardcore (direct-manipulation pose-and-record) [ADAPT]
// content_label: nsfw
// ---------------------------------------------------------------------------
pub mod staging {
    use super::BTreeMap;

    /// One bone transform in milli-units (translation + uniform
    /// scale around the estate's deterministic pose format: the
    /// preset is data layered over a rig, sorted by bone name so
    /// its canonical form is byte-stable).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct BoneTransform {
        pub tx: i32,
        pub ty: i32,
        pub tz: i32,
        pub scale_milli: i32,
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct PosePreset {
        pub name: String,
        pub bones: BTreeMap<String, BoneTransform>,
    }
    impl PosePreset {
        /// Canonical text form (the deterministic clip/pose
        /// format's interchange shape): sorted, fixed layout.
        pub fn to_canonical(&self) -> String {
            let mut out = format!("pose/1 {}\n", self.name);
            for (bone, t) in &self.bones {
                out += &format!("{} {} {} {} {}\n", bone, t.tx, t.ty, t.tz, t.scale_milli);
            }
            out
        }
        pub fn from_canonical(text: &str) -> Option<PosePreset> {
            let mut lines = text.lines();
            let name = lines.next()?.strip_prefix("pose/1 ")?.to_string();
            let mut bones = BTreeMap::new();
            for line in lines {
                let mut p = line.split_whitespace();
                let bone = p.next()?.to_string();
                bones.insert(
                    bone,
                    BoneTransform {
                        tx: p.next()?.parse().ok()?,
                        ty: p.next()?.parse().ok()?,
                        tz: p.next()?.parse().ok()?,
                        scale_milli: p.next()?.parse().ok()?,
                    },
                );
            }
            Some(PosePreset { name, bones })
        }
    }

    /// Sandbox scene-staging over frozen clips: a placed clip is
    /// referenced by its freeze id and cannot be mutated through
    /// the staging session — staging arranges, never edits.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct StagingSession {
        pub placed: Vec<(String, i32, i32)>, // (freeze_id, x, y)
    }
    impl StagingSession {
        pub fn place(&mut self, freeze_id: &str, x: i32, y: i32) {
            self.placed.push((freeze_id.to_string(), x, y));
        }
        pub fn move_placed(&mut self, index: usize, x: i32, y: i32) -> bool {
            match self.placed.get_mut(index) {
                Some(p) => {
                    p.1 = x;
                    p.2 = y;
                    true
                }
                None => false,
            }
        }
        /// The frozen clip itself is immutable from here: there
        /// is deliberately no edit path; this probe names it.
        pub fn clip_is_frozen(&self, _freeze_id: &str) -> bool {
            true
        }
    }

    /// Direct-manipulation pose-and-record: grab samples become
    /// keyframes, and every keyframe set is expressible and
    /// inspectable as code-side canonical text (dual usability:
    /// hand-authored and code-authored forms are the same data).
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct GrabRecorder {
        pub keyframes: Vec<(u64, String, BoneTransform)>, // (tick, bone, transform)
    }
    impl GrabRecorder {
        pub fn grab(&mut self, tick: u64, bone: &str, t: BoneTransform) {
            self.keyframes.push((tick, bone.to_string(), t));
            self.keyframes.sort_by_key(|k| k.0);
        }
        pub fn to_canonical(&self) -> String {
            let mut out = String::from("keyframes/1\n");
            for (tick, bone, t) in &self.keyframes {
                out += &format!(
                    "{} {} {} {} {} {}\n",
                    tick, bone, t.tx, t.ty, t.tz, t.scale_milli
                );
            }
            out
        }
        pub fn from_canonical(text: &str) -> Option<GrabRecorder> {
            let mut lines = text.lines();
            if lines.next()? != "keyframes/1" {
                return None;
            }
            let mut keyframes = Vec::new();
            for line in lines {
                let mut p = line.split_whitespace();
                keyframes.push((
                    p.next()?.parse().ok()?,
                    p.next()?.to_string(),
                    BoneTransform {
                        tx: p.next()?.parse().ok()?,
                        ty: p.next()?.parse().ok()?,
                        tz: p.next()?.parse().ok()?,
                        scale_milli: p.next()?.parse().ok()?,
                    },
                ));
            }
            Some(GrabRecorder { keyframes })
        }
        /// Sample the recorded motion at a tick (step hold: the
        /// last keyframe at or before the tick for that bone).
        pub fn sample(&self, tick: u64, bone: &str) -> Option<BoneTransform> {
            self.keyframes
                .iter()
                .rev()
                .find(|k| k.0 <= tick && k.1 == bone)
                .map(|k| k.2)
        }
    }
}

// ---------------------------------------------------------------------------
// F8 global-input-driven companion animation — Bongo Waifu [ADAPT]
// content_label: nsfw
// OS-level input events drive the companion's scene. This is the
// spec+data core: the drop/mapping table and the rhythm counter
// are data; the OS hook itself is host integration (HELD — a
// global input hook is platform surgery, per-module note in the
// lane record). No Steam Inventory dependency: timed drops roll
// against the local data table only.
// ---------------------------------------------------------------------------
pub mod companion_input {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum InputKind {
        KeyPress,
        MouseClick,
        Scroll,
        MouseMove,
    }
    /// Data: event kind -> animation id, plus the timed-drop
    /// table (item id, rarity weight per 100_000 rolls).
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct CompanionTable {
        pub key_anim: String,
        pub click_anim: String,
        pub scroll_anim: String,
        pub move_anim: String,
        pub drops: Vec<(String, u32)>,
        pub drop_interval_events: u64,
    }
    impl Default for CompanionTable {
        fn default() -> Self {
            Self {
                key_anim: "type-hit".into(),
                click_anim: "click-tap".into(),
                scroll_anim: "scroll-nod".into(),
                move_anim: "glance".into(),
                drops: vec![
                    ("common-hat".into(), 75_000),
                    ("rare-hat".into(), 20_000),
                    ("epic-hat".into(), 4_999),
                    ("legendary-hat".into(), 1),
                ],
                drop_interval_events: 1800,
            }
        }
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Companion {
        pub event_count: u64,
        pub last_anim: String,
        pub drops_earned: Vec<String>,
    }
    impl Companion {
        pub fn on_input(&mut self, t: &CompanionTable, kind: InputKind) -> &str {
            self.event_count += 1;
            self.last_anim = match kind {
                InputKind::KeyPress => t.key_anim.clone(),
                InputKind::MouseClick => t.click_anim.clone(),
                InputKind::Scroll => t.scroll_anim.clone(),
                InputKind::MouseMove => t.move_anim.clone(),
            };
            if self.event_count % t.drop_interval_events.max(1) == 0 {
                // Deterministic roll: the event count is the seed,
                // so twin runs earn identical drops.
                let roll = ((self.event_count * 2654435761) % 100_000) as u32;
                let mut acc = 0u32;
                for (item, w) in &t.drops {
                    acc += w;
                    if roll < acc {
                        self.drops_earned.push(item.clone());
                        break;
                    }
                }
            }
            &self.last_anim
        }
    }
}

// ---------------------------------------------------------------------------
// F9 foreground-voice audio-bus exclusivity — Succubus Cafe [ADAPT]
// content_label: nsfw
// One foregrounded voice layer; all other SFX ducked to mute
// while it is active — a named mixer bus rule, not a per-scene
// hack. Host integration (the real mixer) is HELD; this is the
// rule the mixer applies.
// ---------------------------------------------------------------------------
pub mod voice_bus {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Channel {
        Voice,
        Sfx,
        Music,
    }
    /// The named bus rule: FOREGROUND_VOICE_EXCLUSIVITY.
    pub const RULE_NAME: &str = "foreground-voice-exclusivity";
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Bus {
        pub foreground_voice_active: bool,
    }
    impl Bus {
        /// Gain in milli for a channel under the rule: while a
        /// foreground voice plays, SFX are muted outright and
        /// music ducks to 200; the voice itself is untouched.
        pub fn gain_milli(&self, ch: Channel) -> i32 {
            match (self.foreground_voice_active, ch) {
                (_, Channel::Voice) => 1000,
                (true, Channel::Sfx) => 0,
                (true, Channel::Music) => 200,
                (false, _) => 1000,
            }
        }
    }
}

// ---------------------------------------------------------------------------
// F10 mood-reactive ambience — Dreams of Amelia [ADAPT]
// content_label: nsfw
// A character mood state machine drives music selection, the
// voice-line pool, and available interactions.
// ---------------------------------------------------------------------------
pub mod mood_ambience {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Mood {
        Calm,
        Playful,
        Warm,
        Intense,
        Dark,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum MoodEvent {
        Tease,
        Comfort,
        Praise,
        Provoke,
        Soothe,
    }
    /// Data row per mood: music track id, voice pool id, and the
    /// interactions that mood makes available.
    pub struct MoodRow {
        pub music: &'static str,
        pub voice_pool: &'static str,
        pub interactions: &'static [&'static str],
    }
    pub fn row(m: Mood) -> MoodRow {
        match m {
            Mood::Calm => MoodRow {
                music: "radio-calm",
                voice_pool: "pool-calm",
                interactions: &["talk", "touch"],
            },
            Mood::Playful => MoodRow {
                music: "radio-pop",
                voice_pool: "pool-playful",
                interactions: &["talk", "touch", "tease"],
            },
            Mood::Warm => MoodRow {
                music: "radio-warm",
                voice_pool: "pool-warm",
                interactions: &["talk", "touch", "embrace"],
            },
            Mood::Intense => MoodRow {
                music: "radio-pulse",
                voice_pool: "pool-intense",
                interactions: &["touch", "embrace", "command"],
            },
            Mood::Dark => MoodRow {
                music: "radio-dark",
                voice_pool: "pool-dark",
                interactions: &["command", "watch"],
            },
        }
    }
    pub fn transition(m: Mood, e: MoodEvent) -> Mood {
        use Mood::*;
        use MoodEvent::*;
        match (m, e) {
            (_, Soothe) => Calm,
            (Calm, Tease) => Playful,
            (Calm, Provoke) => Dark,
            (Playful, Praise) => Warm,
            (Playful, Provoke) => Dark,
            (Warm, Tease) => Intense,
            (Warm, Provoke) => Dark,
            (Intense, Comfort) => Warm,
            (Dark, Comfort) => Calm,
            (m, _) => m,
        }
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct MoodMachine {
        pub mood: Mood,
    }
    impl MoodMachine {
        pub fn new() -> Self {
            Self { mood: Mood::Calm }
        }
        pub fn apply(&mut self, e: MoodEvent) {
            self.mood = transition(self.mood, e);
        }
        pub fn music(&self) -> &'static str {
            row(self.mood).music
        }
        pub fn voice_pool(&self) -> &'static str {
            row(self.mood).voice_pool
        }
        pub fn can(&self, interaction: &str) -> bool {
            row(self.mood).interactions.contains(&interaction)
        }
    }
    impl Default for MoodMachine {
        fn default() -> Self {
            Self::new()
        }
    }
}

// ---------------------------------------------------------------------------
// F11 surveillance-feed scene presentation — In-Security [ADAPT]
// content_label: nsfw
// Narrative scenes delivered through switchable in-fiction
// camera feeds the player-as-operator selects. The feed/scene
// binding is data; the renderer compositor hook is host
// integration (HELD, see lane record).
// ---------------------------------------------------------------------------
pub mod surveillance {
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Feed {
        pub id: String,
        pub scene_id: String,
        pub locked: bool,
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct FeedSet {
        pub feeds: Vec<Feed>,
        pub active: usize,
    }
    impl FeedSet {
        /// Operator selects a feed; a locked feed fails closed.
        pub fn select(&mut self, idx: usize) -> bool {
            match self.feeds.get(idx) {
                Some(f) if !f.locked => {
                    self.active = idx;
                    true
                }
                _ => false,
            }
        }
        pub fn unlock(&mut self, feed_id: &str) -> bool {
            match self.feeds.iter_mut().find(|f| f.id == feed_id) {
                Some(f) => {
                    f.locked = false;
                    true
                }
                None => false,
            }
        }
        /// The scene the operator is currently watching.
        pub fn watched_scene(&self) -> Option<&str> {
            self.feeds.get(self.active).map(|f| f.scene_id.as_str())
        }
    }
}

// ---------------------------------------------------------------------------
// F12 visible-body morality mark — Furry Gods [ADAPT]
// content_label: nsfw
// Alignment rendered as a growing/fading mark on the character's
// body, checked diegetically by other characters — not a HUD
// meter.
// ---------------------------------------------------------------------------
pub mod morality_mark {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum MarkSide {
        Light,
        Dark,
        Unmarked,
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Alignment {
        pub value_milli: i32,
    } // -1000 (dark) ..= 1000 (light)
    impl Alignment {
        pub fn shift(&mut self, delta_milli: i32) {
            self.value_milli = (self.value_milli + delta_milli).clamp(-1000, 1000);
        }
        pub fn side(&self) -> MarkSide {
            if self.value_milli > 100 {
                MarkSide::Light
            } else if self.value_milli < -100 {
                MarkSide::Dark
            } else {
                MarkSide::Unmarked
            }
        }
        /// How visibly the mark covers the body (0..=1000): the
        /// renderer's growth parameter, derived — never stored.
        pub fn mark_coverage_milli(&self) -> i32 {
            self.value_milli.abs()
        }
        /// Diegetic check: another character notices the mark
        /// when its coverage passes their perception threshold,
        /// and reacts to its side.
        pub fn noticed_by(&self, perception_milli: i32) -> Option<MarkSide> {
            if self.mark_coverage_milli() >= perception_milli && self.side() != MarkSide::Unmarked {
                Some(self.side())
            } else {
                None
            }
        }
    }
}

#[cfg(test)]
mod tests;
