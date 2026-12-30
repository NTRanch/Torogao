//! Campaign driver (campaign cure, 2026-12-25).
//!
//! Lane F measured the shipped player as a closed, stateless
//! hub: it loaded only the first ADV and SADV scenes and never
//! referenced the core's loop machine, game state, save, or
//! battle systems, so the original's campaign — story
//! progression through the loop cycles to the Loop5 ending —
//! had no counterpart surface in the played build. This module
//! is the wiring: one explicitly owned driver that runs the
//! [`LoopMachine`] calendar over the full adopted script set,
//! sequences the story scenes, arms the dream events and the
//! day-6 forced battles, resolves the leap, and persists the
//! whole state through the core save system (no singleton web,
//! X4 — the census's shape is not reproduced, its behaviour
//! is).
//!
//! Recovered semantics, ported exactly:
//! - The day/loop/leap/dream machinery is [`LoopMachine`]
//!   itself (census R1); this module adds only the scene layer.
//! - The dream scene table ([`dream_scene_num`]) is a line
//!   port of the source's `UI.GetDreamSceneNum`: which
//!   `横会話90xx` scene a (loop, dayIndex) night plays.
//! - The Loop5 episode gates ([`loop5_episode_of_sadv`],
//!   [`loop5_episode_of_adv`]) are line ports of the source's
//!   `Cal.GetLoop5EpisodeOfSadv` / `GetLoop5EpisodeOfAdv`;
//!   the shipped build's release level is
//!   [`LOOP5_RELEASED_EPISODE`] = 16 (`Cal.Loop5ReleasedEpisode`
//!   in a non-editor, non-dev build), so episode 17 (the TE)
//!   stays sealed exactly as it ships.
//!
//! Estate sequencing, named as such (the per-scene trigger
//! graph lives in the source's runtime scene scripts, held
//! only as an unexpanded payload — census §5's measurement
//! limit): within a family, story scenes play in ascending
//! numeric order, SADV before ADV at equal numbers; the
//! episode-gated scenes (episodes 14–16) become eligible at
//! loop 4, as their gates require. Per-activity time costs
//! and the field deck are estate values, stated at their
//! definitions.

use std::collections::{BTreeSet, VecDeque};
use std::path::Path;

use crate::battle::{Battle, Enemy, HandSpec};
use crate::data::Tables;
use crate::save::{Category, CategoryData, GameState, Record, SaveError, Value};
use crate::time_loop::{
    DAY_END_SLICE, DayEndOutcome, DaySixResolution, Edition, LoopMachine,
};

/// The dream scene number for a (loop, dayIndex) night: a
/// line port of `UI.GetDreamSceneNum` (UI.cs:3230).
/// dayIndex runs 1..=3 (days 0/2/4). 0 = no scene tonight.
/// `dream13_released` is the source's `Cal.Dream13Released`
/// (`!AutoPlayConfig.IsSealDream13()` — released in the
/// shipped build, sealed only under an autoplay seal).
pub fn dream_scene_num(loop_counter: u32, day_index: u32, dream13_released: bool) -> u32 {
    match loop_counter {
        0 => day_index,
        1 => match day_index {
            1 => 4,
            2 => 7,
            _ => 8,
        },
        2 => match day_index {
            1 => 5,
            2 => 9,
            _ => 6,
        },
        3 => match day_index {
            1 => 10,
            2 => 12,
            _ => 16,
        },
        4 => {
            if day_index != 1 || !dream13_released {
                0
            } else {
                13
            }
        }
        _ => 0,
    }
}

/// The SADV scene id for a dream scene number
/// (`"横会話" + (9000 + num)`, UI.cs:3046).
pub fn dream_scene_id(scene_num: u32) -> String {
    format!("横会話{}", 9000 + scene_num)
}

/// The Loop5 episode a SADV scene belongs to: a line port of
/// `Cal.GetLoop5EpisodeOfSadv` (Cal.cs:14298), including its
/// trailing-`A` variant rule (an 8-character id ending in `A`
/// keys on its 7-character base). 0 = not an episode scene.
pub fn loop5_episode_of_sadv(sadv_index: &str) -> u32 {
    if sadv_index.is_empty() {
        return 0;
    }
    let chars: Vec<char> = sadv_index.chars().collect();
    let key: String = if chars.len() == 8 && chars[7] == 'A' {
        chars[..7].iter().collect()
    } else {
        sadv_index.to_string()
    };
    match key.as_str() {
        "横会話6025" => 14,
        "横会話6005" | "横会話6035" => 15,
        "横会話6088" | "横会話6091" | "横会話6098" | "横会話6027" | "横会話6026" => 16,
        "横会話6006" | "横会話6036" | "横会話6092" | "横会話6087" | "横会話6037" | "横会話6099"
        | "横会話6089" => 17,
        _ => 0,
    }
}

/// The Loop5 episode an ADV scene number belongs to: a line
/// port of `Cal.GetLoop5EpisodeOfAdv` (Cal.cs:14330).
pub fn loop5_episode_of_adv(adv_id: u32) -> u32 {
    match adv_id {
        6005 => 16,
        6006 => 17,
        _ => 0,
    }
}

/// The shipped build's Loop5 release level
/// (`Cal.Loop5ReleasedEpisode` outside editor/dev builds):
/// episodes up to and including 16 are released; 17 (the TE)
/// is not.
pub const LOOP5_RELEASED_EPISODE: u32 = 16;

/// Whether an episode is released in the shipped build
/// (`Cal.IsLoop5EpisodeReleased`: episode 0 is always open).
pub fn loop5_episode_released(ep: u32) -> bool {
    ep == 0 || LOOP5_RELEASED_EPISODE >= ep
}

/// The loop at which episode-gated scenes open (the source's
/// Loop5 gate: `Save.p.loop_counter >= 4`).
pub const LOOP5_LOOP: u32 = 4;

/// Player hit points at full health (estate value; the
/// source's HP economy is deck-built and not censused as a
/// single constant).
pub const MAX_HP: i64 = 100;

/// Time slices each activity consumes (estate values; the
/// recovered invariants are the day length and the day-end
/// sequence, both [`LoopMachine`]'s).
pub const COST_STORY: u8 = 2;
pub const COST_SCHOOL: u8 = 3;
pub const COST_SEX_ROOM: u8 = 3;
pub const COST_FIELD: u8 = 4;

/// A hub activity the player can choose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    Story,
    School,
    Field,
    SexRoom,
    Rest,
}

/// The day-6 forced resolution, as a battle kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BattleKind {
    /// An ordinary field/dungeon encounter.
    Field,
    /// Loop 0 / free edition day 6: the noise-defeat battle
    /// (the source's `ForceNoiseDefeatBattle` — a scripted
    /// loss that arms the first leap).
    NoiseDefeat,
    /// Paid, past loop 0, day 6: the last dungeon
    /// (`ForceLastDungeon`); winning it is the chaos-noise
    /// win the leap gate past loop 0 requires.
    LastDungeon,
}

/// One thing the campaign asks the surface to do next.
/// Events that present content (scenes, the sex room, a
/// battle) need a completion report back
/// ([`Campaign::notify_script_finished`],
/// [`Campaign::notify_sex_room_exited`],
/// [`Campaign::notify_battle_finished`]); the rest are
/// notifications the surface may simply observe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CampaignEvent {
    /// Play this ADV scene (Adv phase script).
    PlayAdv { id: String },
    /// Play this SADV scene (Classroom phase script).
    PlaySadv { id: String },
    /// Enter the sex-room phase.
    EnterSexRoom,
    /// Enter the field phase and run this battle kind.
    EnterField { kind: BattleKind },
    /// Return to the Home hub.
    GoHome,
    /// A day ended and the next began (payload: the new day).
    DayEnded { day: u8 },
    /// A dream scene is about to play (it is queued as the
    /// next `PlaySadv`): scene number + dream event id.
    Dream { scene_num: u32, event_id: u32 },
    /// The leap ran; payload is the loop counter now current.
    Leaped { loop_counter: u32 },
    /// The story activity found no eligible scene (the
    /// remaining scenes wait for a later loop).
    StoryExhausted,
    /// The campaign reached its ending (Loop5 episode 16
    /// played at loop 4; the queue is exhausted).
    CampaignCleared,
}

impl CampaignEvent {
    /// Whether the surface must report completion before the
    /// campaign can continue.
    pub fn needs_completion(&self) -> bool {
        matches!(
            self,
            CampaignEvent::PlayAdv { .. }
                | CampaignEvent::PlaySadv { .. }
                | CampaignEvent::EnterSexRoom
                | CampaignEvent::EnterField { .. }
        )
    }
}

/// What a queued scene is for (bookkeeping for completion).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SceneRole {
    Intro,
    Story,
    School,
    Dream,
}

/// A queued unit of work, richer than the public event.
#[derive(Clone, Debug)]
enum Pending {
    Adv { id: String, role: SceneRole },
    Sadv { id: String, role: SceneRole },
    SexRoom,
    Field { kind: BattleKind },
    Note(CampaignEvent),
}

/// The completion the campaign is currently waiting on.
#[derive(Clone, Debug)]
enum Current {
    Scene { id: String, is_adv: bool, role: SceneRole },
    SexRoom,
    Battle { kind: BattleKind },
}

/// One story scene in the merged queue.
#[derive(Clone, Debug)]
struct StoryScene {
    id: String,
    is_adv: bool,
    num: u32,
    ep: u32,
}

/// The numeric tail of a scene id (`ADV 6001` -> 6001,
/// `横会話6026` -> 6026, `横会話6001A` -> 6001); `None` when
/// the id carries no digits.
fn numeric_tail(id: &str) -> Option<u32> {
    let digits: String = id
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse().ok()
    }
}

/// The campaign driver. Owns the loop machine, the scene
/// queues derived from the adopted tables, the seen sets,
/// and the event queue the surface drains.
#[derive(Clone, Debug)]
pub struct Campaign {
    machine: LoopMachine,
    story: Vec<StoryScene>,
    school: Vec<String>,
    seen: BTreeSet<String>,
    school_cursor: usize,
    intro_done: bool,
    cleared: bool,
    player_hp: i64,
    queue: VecDeque<Pending>,
    current: Option<Current>,
    pending_activity: Option<Activity>,
    started: bool,
}

impl Campaign {
    /// A campaign over the adopted tables, not yet begun.
    /// The scene queues are derived from the tables as they
    /// stand: every story-family scene in the data is queued
    /// (episode-17 scenes are sealed, per the shipped build's
    /// release level — they are counted by
    /// [`Campaign::sealed_scenes`], never queued).
    pub fn new(tables: &Tables) -> Campaign {
        let mut story: Vec<StoryScene> = Vec::new();
        // ADV story family: the early beats (numbers 1..=99,
        // the 0011–0021 set) and the 6xxx story family. The
        // 1000/1001 pair is the opening (intro, below); the
        // 9xxx rows and ADV 0000 are label-class rows the
        // sex-room/menu surfaces own, not story scenes.
        let mut adv_ids: Vec<String> = Vec::new();
        for row in &tables.adv {
            if !adv_ids.contains(&row.id) {
                adv_ids.push(row.id.clone());
            }
        }
        for id in &adv_ids {
            let Some(num) = numeric_tail(id) else {
                continue;
            };
            let in_family = (1..=99).contains(&num) || (6000..=6999).contains(&num);
            if !in_family {
                continue;
            }
            let ep = loop5_episode_of_adv(num);
            if ep > 0 && !loop5_episode_released(ep) {
                continue; // sealed (episode 17)
            }
            story.push(StoryScene {
                id: id.clone(),
                is_adv: true,
                num,
                ep,
            });
        }
        // SADV story family: the 6xxx episode scenes.
        let mut sadv_ids: Vec<String> = Vec::new();
        for row in &tables.sadv {
            if !sadv_ids.contains(&row.id) {
                sadv_ids.push(row.id.clone());
            }
        }
        for id in &sadv_ids {
            let Some(num) = numeric_tail(id) else {
                continue;
            };
            if !(6000..=6999).contains(&num) {
                continue;
            }
            let ep = loop5_episode_of_sadv(id);
            if ep > 0 && !loop5_episode_released(ep) {
                continue; // sealed (episode 17)
            }
            story.push(StoryScene {
                id: id.clone(),
                is_adv: false,
                num,
                ep,
            });
        }
        // Ascending numeric order; SADV before ADV at equal
        // numbers (the SADV scene carries the ADV call in the
        // source's scene system).
        story.sort_by_key(|a| (a.num, a.is_adv));
        // Daytime (school) scenes: every SADV scene outside
        // the dream family (9xxx) and the episode family
        // (6xxx), in table order.
        let school: Vec<String> = sadv_ids
            .iter()
            .filter(|id| {
                numeric_tail(id).is_some_and(|n| n < 6000 || (7000..=8999).contains(&n))
            })
            .cloned()
            .collect();
        Campaign {
            machine: LoopMachine::new(Edition::Paid),
            story,
            school,
            seen: BTreeSet::new(),
            school_cursor: 0,
            intro_done: false,
            cleared: false,
            player_hp: MAX_HP,
            queue: VecDeque::new(),
            current: None,
            pending_activity: None,
            started: false,
        }
    }

    /// The story scenes the shipped build seals (episode 17),
    /// derived from the tables the same way as the queue:
    /// present in the data, never queued.
    pub fn sealed_scenes(tables: &Tables) -> Vec<String> {
        let mut out = Vec::new();
        let mut adv_ids: Vec<String> = Vec::new();
        for row in &tables.adv {
            if !adv_ids.contains(&row.id) {
                adv_ids.push(row.id.clone());
            }
        }
        for id in &adv_ids {
            if let Some(num) = numeric_tail(id) {
                let ep = loop5_episode_of_adv(num);
                if ep > 0 && !loop5_episode_released(ep) {
                    out.push(id.clone());
                }
            }
        }
        let mut sadv_ids: Vec<String> = Vec::new();
        for row in &tables.sadv {
            if !sadv_ids.contains(&row.id) {
                sadv_ids.push(row.id.clone());
            }
        }
        for id in &sadv_ids {
            let ep = loop5_episode_of_sadv(id);
            if ep > 0 && !loop5_episode_released(ep) {
                out.push(id.clone());
            }
        }
        out
    }

    pub fn machine(&self) -> &LoopMachine {
        &self.machine
    }

    pub fn is_started(&self) -> bool {
        self.started
    }

    pub fn is_cleared(&self) -> bool {
        self.cleared
    }

    pub fn player_hp(&self) -> i64 {
        self.player_hp
    }

    /// Story scenes played / queued (released scenes only).
    pub fn story_progress(&self) -> (usize, usize) {
        let played = self
            .story
            .iter()
            .filter(|s| self.seen.contains(&seen_key(s)))
            .count();
        (played, self.story.len())
    }

    /// One HUD line: the calendar + story state.
    pub fn status_line(&self) -> String {
        let (played, total) = self.story_progress();
        format!(
            "LOOP {} · DAY {} · TIME {}/{} · story {}/{} · HP {}",
            self.machine.loop_counter,
            self.machine.loop_day,
            self.machine.loop_time,
            DAY_END_SLICE,
            played,
            total,
            self.player_hp,
        )
    }

    /// Begin a new game: the opening plays (ADV 1000's label
    /// scene, then ADV 1001's opening proper — the tables'
    /// own 【オープニング】 marker), then the hub opens.
    pub fn begin_new_game(&mut self, tables: &Tables) {
        self.machine = LoopMachine::new(Edition::Paid);
        self.seen.clear();
        self.school_cursor = 0;
        self.intro_done = false;
        self.cleared = false;
        self.player_hp = MAX_HP;
        self.queue.clear();
        self.current = None;
        self.pending_activity = None;
        self.started = true;
        for id in ["ADV 1000", "ADV 1001"] {
            if tables.adv.iter().any(|r| r.id == id) {
                self.queue.push_back(Pending::Adv {
                    id: id.to_string(),
                    role: SceneRole::Intro,
                });
            }
        }
        if self.queue.is_empty() {
            self.intro_done = true;
        }
    }

    /// Take the next event for the surface, if any. Popping a
    /// content event arms its completion slot; the surface
    /// reports back through the `notify_*` methods.
    pub fn take_event(&mut self) -> Option<CampaignEvent> {
        let pending = self.queue.pop_front()?;
        match pending {
            Pending::Adv { id, role } => {
                self.current = Some(Current::Scene {
                    id: id.clone(),
                    is_adv: true,
                    role,
                });
                Some(CampaignEvent::PlayAdv { id })
            }
            Pending::Sadv { id, role } => {
                self.current = Some(Current::Scene {
                    id: id.clone(),
                    is_adv: false,
                    role,
                });
                Some(CampaignEvent::PlaySadv { id })
            }
            Pending::SexRoom => {
                self.current = Some(Current::SexRoom);
                Some(CampaignEvent::EnterSexRoom)
            }
            Pending::Field { kind } => {
                self.current = Some(Current::Battle { kind });
                Some(CampaignEvent::EnterField { kind })
            }
            Pending::Note(ev) => Some(ev),
        }
    }

    /// Whether the campaign is waiting on a content event's
    /// completion.
    pub fn awaiting_completion(&self) -> bool {
        self.current.is_some()
    }

    /// Choose a hub activity. Queues the activity's content;
    /// its time cost is charged when the content completes
    /// (Rest charges immediately — it has no content).
    pub fn act(&mut self, activity: Activity) {
        match activity {
            Activity::Story => {
                if let Some(scene) = self.next_story_scene() {
                    let pending = if scene.is_adv {
                        Pending::Adv {
                            id: scene.id.clone(),
                            role: SceneRole::Story,
                        }
                    } else {
                        Pending::Sadv {
                            id: scene.id.clone(),
                            role: SceneRole::Story,
                        }
                    };
                    self.queue.push_back(pending);
                    self.pending_activity = Some(Activity::Story);
                } else {
                    self.queue
                        .push_back(Pending::Note(CampaignEvent::StoryExhausted));
                }
            }
            Activity::School => {
                if self.school.is_empty() {
                    self.queue
                        .push_back(Pending::Note(CampaignEvent::StoryExhausted));
                    return;
                }
                let id = self.school[self.school_cursor % self.school.len()].clone();
                self.school_cursor += 1;
                self.queue.push_back(Pending::Sadv {
                    id,
                    role: SceneRole::School,
                });
                self.pending_activity = Some(Activity::School);
            }
            Activity::Field => {
                self.queue.push_back(Pending::Field {
                    kind: BattleKind::Field,
                });
                self.pending_activity = Some(Activity::Field);
            }
            Activity::SexRoom => {
                self.queue.push_back(Pending::SexRoom);
                self.pending_activity = Some(Activity::SexRoom);
            }
            Activity::Rest => {
                self.complete_activity(Activity::Rest);
            }
        }
    }

    /// The next unplayed story scene whose episode gate is
    /// open at the current loop (episode-gated scenes —
    /// episodes 14–16 — open at [`LOOP5_LOOP`]).
    fn next_story_scene(&self) -> Option<&StoryScene> {
        self.story.iter().find(|s| {
            !self.seen.contains(&seen_key(s))
                && (s.ep == 0 || self.machine.loop_counter >= LOOP5_LOOP)
        })
    }

    /// Report that the current scene finished playing.
    pub fn notify_script_finished(&mut self) {
        let Some(Current::Scene { id, is_adv, role }) = self.current.take() else {
            return;
        };
        match role {
            SceneRole::Intro => {
                if !self.queue.iter().any(|p| matches!(p, Pending::Adv { role: SceneRole::Intro, .. } | Pending::Sadv { role: SceneRole::Intro, .. })) {
                    self.intro_done = true;
                }
            }
            SceneRole::Story => {
                self.seen.insert(format!("{}:{id}", if is_adv { "A" } else { "S" }));
                self.check_cleared();
            }
            SceneRole::School => {}
            SceneRole::Dream => {
                self.machine.consume_dream_event();
                self.player_hp = MAX_HP;
            }
        }
        if let Some(activity) = self.pending_activity.take() {
            self.complete_activity(activity);
        }
        self.queue_go_home_if_idle();
    }

    /// When nothing but notifications remains queued, the
    /// surface returns to the hub (a finished scene with no
    /// campaign successor leaves the player at Home — the
    /// morning after a dream, the end of a school scene, the
    /// close of the intro).
    fn queue_go_home_if_idle(&mut self) {
        let has_content = self.queue.iter().any(|p| {
            matches!(
                p,
                Pending::Adv { .. } | Pending::Sadv { .. } | Pending::SexRoom | Pending::Field { .. }
            )
        });
        if !has_content {
            self.queue.push_back(Pending::Note(CampaignEvent::GoHome));
        }
    }

    /// Report that the sex-room session was exited.
    pub fn notify_sex_room_exited(&mut self) {
        if !matches!(self.current, Some(Current::SexRoom)) {
            return;
        }
        self.current = None;
        if let Some(activity) = self.pending_activity.take() {
            self.complete_activity(activity);
        }
    }

    /// Report a battle's resolution. Field battles bank
    /// their rewards and charge the activity; the forced
    /// day-6 battles resolve the leap.
    pub fn notify_battle_finished(&mut self, victory: bool, player_hp_after: i64) {
        let Some(Current::Battle { kind }) = self.current.take() else {
            return;
        };
        match kind {
            BattleKind::Field => {
                if victory {
                    self.machine.cycle.magic_key += 1;
                    self.machine.cycle.ink_exp += 25 * (self.machine.loop_counter as i64 + 1);
                    self.player_hp = player_hp_after.clamp(1, MAX_HP);
                } else {
                    // A field defeat drags the party home at
                    // half health (estate rule).
                    self.player_hp = MAX_HP / 2;
                }
                if let Some(activity) = self.pending_activity.take() {
                    self.complete_activity(activity);
                }
                self.queue_go_home_if_idle();
            }
            BattleKind::NoiseDefeat | BattleKind::LastDungeon => {
                if kind == BattleKind::LastDungeon && victory {
                    // The chaos-noise win the leap gate past
                    // loop 0 requires.
                    self.machine.career.chaos_noise_win = true;
                }
                // The leap's shipped-stage fact: a chaos
                // stage is shipped for loops 0..=3 (the
                // campaign's own span); at loop 4 the gate
                // closes and the cycle simply restarts, as
                // the machine's semantics prescribe.
                let shipped = self.machine.loop_counter < LOOP5_LOOP;
                self.machine.time_leap(shipped);
                self.player_hp = MAX_HP;
                self.queue.push_back(Pending::Note(CampaignEvent::Leaped {
                    loop_counter: self.machine.loop_counter,
                }));
                self.queue.push_back(Pending::Note(CampaignEvent::GoHome));
                self.check_cleared();
            }
        }
    }

    /// Charge an activity's time cost and, when the day ends,
    /// run the day-end sequence (dream arming, the day-6
    /// pre-leap) exactly as the machine prescribes.
    fn complete_activity(&mut self, activity: Activity) {
        match activity {
            Activity::Story => self.machine.advance_time(COST_STORY),
            Activity::School => self.machine.advance_time(COST_SCHOOL),
            Activity::SexRoom => self.machine.advance_time(COST_SEX_ROOM),
            Activity::Field => self.machine.advance_time(COST_FIELD),
            Activity::Rest => self.machine.advance_time(DAY_END_SLICE),
        }
        if self.machine.loop_time < DAY_END_SLICE {
            return;
        }
        self.resolve_day_end();
    }

    /// The day-end sequence: rewards bank inside
    /// [`LoopMachine::end_day`]; a dream event queues its
    /// scene for the night; day 6 queues the forced battle.
    fn resolve_day_end(&mut self) {
        let day = self.machine.loop_day;
        let day_index = day as u32 / 2 + 1;
        let scene_num = dream_scene_num(self.machine.loop_counter, day_index, true);
        match self.machine.end_day(scene_num > 0) {
            DayEndOutcome::Advanced => {
                self.player_hp = MAX_HP;
                self.queue.push_back(Pending::Note(CampaignEvent::DayEnded {
                    day: self.machine.loop_day,
                }));
            }
            DayEndOutcome::DreamEvent(event_id) => {
                // The machine armed the event and advanced
                // the day; the scene plays tonight, and its
                // completion consumes the event.
                self.queue.push_back(Pending::Note(CampaignEvent::Dream {
                    scene_num,
                    event_id,
                }));
                self.queue.push_back(Pending::Sadv {
                    id: dream_scene_id(scene_num),
                    role: SceneRole::Dream,
                });
                self.queue.push_back(Pending::Note(CampaignEvent::DayEnded {
                    day: self.machine.loop_day,
                }));
            }
            DayEndOutcome::PreLeap => {
                let kind = match self.machine.day_six_resolution() {
                    DaySixResolution::NoiseDefeatBattle => BattleKind::NoiseDefeat,
                    DaySixResolution::LastDungeon => BattleKind::LastDungeon,
                };
                self.queue.push_back(Pending::Field { kind });
            }
            DayEndOutcome::NotDayEnd => {}
        }
    }

    /// The ending check: the campaign is cleared when every
    /// released story scene has played and the calendar has
    /// reached the Loop5 loop — the queue exhausted at
    /// loop 4 means episode 16 (the ending) has played.
    fn check_cleared(&mut self) {
        if self.cleared || self.machine.loop_counter < LOOP5_LOOP {
            return;
        }
        if self.next_story_scene().is_none()
            && self.story.iter().all(|s| self.seen.contains(&seen_key(s)))
        {
            self.cleared = true;
            self.queue
                .push_back(Pending::Note(CampaignEvent::CampaignCleared));
        }
    }

    // -----------------------------------------------------------------
    // Battles (estate deck/encounter values, named at the top)
    // -----------------------------------------------------------------

    /// The field deck: four hands, attack growing with the
    /// loop (estate values — the source's deck is
    /// player-built from collected hands; the campaign's
    /// fixed deck is the substitute, as the census's row-19
    /// precedent names such substitutes).
    pub fn deck(&self) -> Vec<HandSpec> {
        let bonus = self.machine.loop_counter as i64 * 2;
        [12, 9, 15, 7]
            .iter()
            .enumerate()
            .map(|(i, atk)| HandSpec::new(i as u32 + 1, atk + bonus))
            .collect()
    }

    /// The battle for a `kind`, at the campaign's current
    /// calendar state and hit points.
    pub fn make_battle(&self, kind: BattleKind) -> Battle {
        let loop_n = self.machine.loop_counter as i64;
        let enemies = match kind {
            BattleKind::Field => {
                let count = 2 + (loop_n.min(2) as usize);
                (0..count)
                    .map(|_| {
                        Enemy::new(
                            50 + 40 * loop_n + 10 * self.machine.loop_day as i64,
                            3 + loop_n,
                            90,
                        )
                    })
                    .collect()
            }
            BattleKind::NoiseDefeat => (0..3)
                .map(|_| Enemy::new(999, 25, 40))
                .collect(),
            BattleKind::LastDungeon => (0..4)
                .map(|_| Enemy::new(110 + 30 * loop_n, 4 + loop_n, 120))
                .collect(),
        };
        Battle::new(self.deck(), enemies, self.player_hp)
    }

    // -----------------------------------------------------------------
    // Persistence (the core save system; Pla record keys)
    // -----------------------------------------------------------------

    /// Snapshot the campaign into a save-system state. The
    /// calendar rides the Pla record's own census keys
    /// (`loop_counter`, `loop_day` — the slot summary reads
    /// them); campaign keys are `campaign_`-prefixed.
    pub fn to_game_state(&self) -> GameState {
        let mut state = GameState::new();
        let mut pla = Record::new();
        let m = &self.machine;
        pla.insert("loop_counter".into(), Value::Int(m.loop_counter as i64));
        pla.insert("loop_day".into(), Value::Int(m.loop_day as i64));
        pla.insert("loop_time".into(), Value::Int(m.loop_time as i64));
        pla.insert("loop_time_over".into(), Value::Int(m.loop_time_over as i64));
        pla.insert("cycle_magic_key".into(), Value::Int(m.cycle.magic_key));
        pla.insert("cycle_ink_exp".into(), Value::Int(m.cycle.ink_exp));
        pla.insert("cycle_inmon_lv".into(), Value::Int(m.cycle.inmon_lv));
        pla.insert("cycle_heart_rank".into(), Value::Int(m.cycle.heart_rank));
        pla.insert(
            "cycle_use_hands_max".into(),
            Value::Int(m.cycle.use_hands_max),
        );
        pla.insert(
            "cycle_study_power".into(),
            Value::List(m.cycle.study_power.iter().map(|v| Value::Int(*v)).collect()),
        );
        pla.insert(
            "cycle_buffs".into(),
            Value::List(m.cycle.buffs.iter().map(|v| Value::Int(*v)).collect()),
        );
        pla.insert("career_h_tama".into(), Value::Int(m.career.h_tama));
        pla.insert(
            "career_acme_count_total".into(),
            Value::Int(m.career.acme_count_total),
        );
        pla.insert(
            "career_total_leaps".into(),
            Value::Int(m.career.total_leaps as i64),
        );
        let mut mask: i64 = 0;
        for (i, seen) in m.career.dream_seen.iter().enumerate() {
            if *seen {
                mask |= 1 << i;
            }
        }
        pla.insert("career_dream_seen_mask".into(), Value::Int(mask));
        pla.insert(
            "career_chaos_noise_win".into(),
            Value::Flag(m.career.chaos_noise_win),
        );
        pla.insert(
            "career_chaos_cursor".into(),
            Value::Int(m.career.chaos_theme_cursor as i64),
        );
        pla.insert(
            "dream_event_active".into(),
            Value::Int(m.dream_event_active as i64),
        );
        pla.insert(
            "campaign_seen".into(),
            Value::List(self.seen.iter().map(|s| Value::Text(s.clone())).collect()),
        );
        pla.insert(
            "campaign_school_cursor".into(),
            Value::Int(self.school_cursor as i64),
        );
        pla.insert("campaign_intro_done".into(), Value::Flag(self.intro_done));
        pla.insert("campaign_cleared".into(), Value::Flag(self.cleared));
        pla.insert("campaign_player_hp".into(), Value::Int(self.player_hp));
        state
            .categories
            .insert(Category::Pla, CategoryData::Record(pla));
        state
    }

    /// Rebuild a campaign from a loaded state over the
    /// adopted tables. A dream event armed but unplayed at
    /// save time is re-queued (its scene plays on entry).
    pub fn from_game_state(state: &GameState, tables: &Tables) -> Campaign {
        let mut campaign = Campaign::new(tables);
        let Some(pla) = state.pla() else {
            return campaign;
        };
        let get_i = |key: &str| -> i64 {
            match pla.get(key) {
                Some(Value::Int(v)) => *v,
                _ => 0,
            }
        };
        let get_flag = |key: &str| -> bool {
            matches!(pla.get(key), Some(Value::Flag(true)))
        };
        let get_list_i = |key: &str, out: &mut [i64]| {
            if let Some(Value::List(items)) = pla.get(key) {
                for (slot, item) in out.iter_mut().zip(items.iter()) {
                    if let Value::Int(v) = item {
                        *slot = *v;
                    }
                }
            }
        };
        let m = &mut campaign.machine;
        m.loop_counter = get_i("loop_counter").max(0) as u32;
        m.loop_day = get_i("loop_day").clamp(0, 6) as u8;
        m.loop_time = get_i("loop_time").clamp(0, 11) as u8;
        m.loop_time_over = get_i("loop_time_over").max(0) as u8;
        m.cycle.magic_key = get_i("cycle_magic_key");
        m.cycle.ink_exp = get_i("cycle_ink_exp");
        m.cycle.inmon_lv = get_i("cycle_inmon_lv");
        m.cycle.heart_rank = get_i("cycle_heart_rank");
        m.cycle.use_hands_max = get_i("cycle_use_hands_max");
        get_list_i("cycle_study_power", &mut m.cycle.study_power);
        get_list_i("cycle_buffs", &mut m.cycle.buffs);
        m.career.h_tama = get_i("career_h_tama");
        m.career.acme_count_total = get_i("career_acme_count_total");
        m.career.total_leaps = get_i("career_total_leaps").max(0) as u64;
        let mask = get_i("career_dream_seen_mask");
        for (i, slot) in m.career.dream_seen.iter_mut().enumerate() {
            *slot = (mask >> i) & 1 == 1;
        }
        m.career.chaos_noise_win = get_flag("career_chaos_noise_win");
        m.career.chaos_theme_cursor = get_i("career_chaos_cursor").max(0) as u32;
        m.dream_event_active = get_i("dream_event_active").max(0) as u32;
        if let Some(Value::List(items)) = pla.get("campaign_seen") {
            for item in items {
                if let Value::Text(s) = item {
                    campaign.seen.insert(s.clone());
                }
            }
        }
        campaign.school_cursor = get_i("campaign_school_cursor").max(0) as usize;
        campaign.intro_done = get_flag("campaign_intro_done");
        campaign.cleared = get_flag("campaign_cleared");
        campaign.player_hp = get_i("campaign_player_hp").clamp(1, MAX_HP);
        if campaign.player_hp == 0 {
            campaign.player_hp = MAX_HP;
        }
        campaign.started = true;
        // An armed-but-unplayed dream re-queues its scene.
        if campaign.machine.dream_event_active > 0 {
            // The scene num is a pure function of the night
            // the event was armed on: the day just ended.
            let day_index = (campaign.machine.loop_day as u32).div_ceil(2).clamp(1, 3);
            let scene_num = dream_scene_num(
                campaign.machine.loop_counter,
                day_index,
                true,
            );
            if scene_num > 0 {
                campaign.queue.push_back(Pending::Sadv {
                    id: dream_scene_id(scene_num),
                    role: SceneRole::Dream,
                });
            } else {
                campaign.machine.consume_dream_event();
            }
        }
        campaign
    }

    // -----------------------------------------------------------------
    // Surface state (the hosted core's continuity)
    // -----------------------------------------------------------------

    /// The campaign's transient surface state as a text
    /// block: the event queue, the armed completion slot,
    /// the pending activity, and the started flag — the part
    /// of the state the Pla projection (and so the title's
    /// own save format) does not carry. The hosted core
    /// ([`crate::campaign_host`]) embeds this block in its
    /// save blob so a hosted load continues exactly, which
    /// the runtime contract requires; the title's save stack
    /// does not use it and its format is unchanged.
    ///
    /// Grammar (one fact per line, ids as hex of their
    /// UTF-8 bytes so any id round-trips):
    /// `surface/1`, `started <0|1>`, `pending <activity>`,
    /// `current <slot>`, zero or more `queue <item>` lines,
    /// `end`.
    pub fn surface_snapshot(&self) -> String {
        let mut out = String::from("surface/1\n");
        out.push_str(if self.started {
            "started 1\n"
        } else {
            "started 0\n"
        });
        out.push_str(&format!(
            "pending {}\n",
            activity_token(self.pending_activity)
        ));
        out.push_str(&format!("current {}\n", current_token(&self.current)));
        for item in &self.queue {
            out.push_str(&format!("queue {}\n", pending_token(item)));
        }
        out.push_str("end");
        out
    }

    /// Restore a surface block written by
    /// [`Campaign::surface_snapshot`], replacing the queue,
    /// the armed slot, the pending activity, and the
    /// started flag wholesale (any state a projection
    /// rebuild derived — a re-queued dream scene, say — is
    /// superseded by the snapshot, which is authoritative).
    /// Parses strictly and transactionally: on any
    /// deviation the campaign is left untouched and an
    /// error naming the deviation is returned.
    pub fn restore_surface(&mut self, text: &str) -> Result<(), String> {
        let mut lines = text.lines();
        if lines.next() != Some("surface/1") {
            return Err("surface block does not open with 'surface/1'".to_string());
        }
        let started = match lines.next() {
            Some("started 0") => false,
            Some("started 1") => true,
            other => return Err(format!("surface block's started line is {other:?}")),
        };
        let pending_line = lines
            .next()
            .ok_or_else(|| "surface block has no pending line".to_string())?;
        let pending = parse_activity_token(
            pending_line
                .strip_prefix("pending ")
                .ok_or_else(|| format!("surface pending line '{pending_line}' is malformed"))?,
        )
        .ok_or_else(|| format!("surface pending line '{pending_line}' names no activity"))?;
        let current_line = lines
            .next()
            .ok_or_else(|| "surface block has no current line".to_string())?;
        let current = parse_current_token(
            current_line
                .strip_prefix("current ")
                .ok_or_else(|| format!("surface current line '{current_line}' is malformed"))?,
        )?;
        let mut queue = VecDeque::new();
        let mut saw_end = false;
        for line in lines {
            if line == "end" {
                saw_end = true;
                break;
            }
            let item = line
                .strip_prefix("queue ")
                .ok_or_else(|| format!("surface line '{line}' is not a queue line"))?;
            queue.push_back(parse_pending_token(item)?);
        }
        if !saw_end {
            return Err("surface block has no 'end' line".to_string());
        }
        // Every line parsed; only now does the campaign change.
        self.started = started;
        self.pending_activity = pending;
        self.current = current;
        self.queue = queue;
        Ok(())
    }

    /// Persist the campaign into `dir` via the save system.
    pub fn save(&self, dir: &Path) -> Result<(), SaveError> {
        crate::save::write_save(dir, &self.to_game_state())
    }

    /// Load a campaign from `dir` via the save system.
    pub fn load(dir: &Path, tables: &Tables) -> Result<Campaign, SaveError> {
        let outcome = crate::save::load_save(dir)?;
        Ok(Campaign::from_game_state(&outcome.state, tables))
    }

    /// Whether a readable save slot exists in `dir`.
    pub fn save_exists(dir: &Path) -> bool {
        crate::save::slot_info(dir).is_ok()
    }
}

// -----------------------------------------------------------------
// Surface-state token grammar (Campaign::surface_snapshot's
// helpers; the parsers are the tokens' exact inverses).
// -----------------------------------------------------------------

/// Hex of a text id's UTF-8 bytes (the surface grammar's id
/// encoding, so ids with spaces or non-ASCII text round-trip).
fn surface_hex(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for byte in text.as_bytes() {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// The inverse of [`surface_hex`]; `None` on any deviation.
fn surface_unhex(hex: &str) -> Option<String> {
    if hex.len() % 2 != 0 {
        return None;
    }
    let mut raw = Vec::with_capacity(hex.len() / 2);
    let mut chars = hex.bytes();
    while let Some(hi) = chars.next() {
        let lo = chars.next()?;
        raw.push(u8::from_str_radix(std::str::from_utf8(&[hi, lo]).ok()?, 16).ok()?);
    }
    String::from_utf8(raw).ok()
}

fn role_token(role: SceneRole) -> &'static str {
    match role {
        SceneRole::Intro => "intro",
        SceneRole::Story => "story",
        SceneRole::School => "school",
        SceneRole::Dream => "dream",
    }
}

fn parse_role_token(token: &str) -> Option<SceneRole> {
    match token {
        "intro" => Some(SceneRole::Intro),
        "story" => Some(SceneRole::Story),
        "school" => Some(SceneRole::School),
        "dream" => Some(SceneRole::Dream),
        _ => None,
    }
}

fn kind_token(kind: BattleKind) -> &'static str {
    match kind {
        BattleKind::Field => "field",
        BattleKind::NoiseDefeat => "noise_defeat",
        BattleKind::LastDungeon => "last_dungeon",
    }
}

fn parse_kind_token(token: &str) -> Option<BattleKind> {
    match token {
        "field" => Some(BattleKind::Field),
        "noise_defeat" => Some(BattleKind::NoiseDefeat),
        "last_dungeon" => Some(BattleKind::LastDungeon),
        _ => None,
    }
}

fn activity_token(activity: Option<Activity>) -> &'static str {
    match activity {
        None => "none",
        Some(Activity::Story) => "story",
        Some(Activity::School) => "school",
        Some(Activity::Field) => "field",
        Some(Activity::SexRoom) => "sex_room",
        Some(Activity::Rest) => "rest",
    }
}

/// Parses an activity token: the outer `None` is a deviation,
/// the inner value is the pending activity (`none` parses to
/// `Some(None)`).
fn parse_activity_token(token: &str) -> Option<Option<Activity>> {
    match token {
        "none" => Some(None),
        "story" => Some(Some(Activity::Story)),
        "school" => Some(Some(Activity::School)),
        "field" => Some(Some(Activity::Field)),
        "sex_room" => Some(Some(Activity::SexRoom)),
        "rest" => Some(Some(Activity::Rest)),
        _ => None,
    }
}

/// One campaign event's surface token (the grammar for
/// `Pending::Note` payloads; [`parse_event_token`] is its
/// exact inverse).
fn event_token(event: &CampaignEvent) -> String {
    match event {
        CampaignEvent::PlayAdv { id } => format!("play_adv {}", surface_hex(id)),
        CampaignEvent::PlaySadv { id } => format!("play_sadv {}", surface_hex(id)),
        CampaignEvent::EnterSexRoom => "enter_sex_room".to_string(),
        CampaignEvent::EnterField { kind } => format!("enter_field {}", kind_token(*kind)),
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

fn parse_event_token(token: &str) -> Option<CampaignEvent> {
    if let Some(hex) = token.strip_prefix("play_adv ") {
        return Some(CampaignEvent::PlayAdv {
            id: surface_unhex(hex)?,
        });
    }
    if let Some(hex) = token.strip_prefix("play_sadv ") {
        return Some(CampaignEvent::PlaySadv {
            id: surface_unhex(hex)?,
        });
    }
    if let Some(kind) = token.strip_prefix("enter_field ") {
        return Some(CampaignEvent::EnterField {
            kind: parse_kind_token(kind)?,
        });
    }
    if let Some(day) = token.strip_prefix("day_ended ") {
        return Some(CampaignEvent::DayEnded {
            day: day.parse().ok()?,
        });
    }
    if let Some(rest) = token.strip_prefix("dream ") {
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
    if let Some(n) = token.strip_prefix("leaped ") {
        return Some(CampaignEvent::Leaped {
            loop_counter: n.parse().ok()?,
        });
    }
    match token {
        "enter_sex_room" => Some(CampaignEvent::EnterSexRoom),
        "go_home" => Some(CampaignEvent::GoHome),
        "story_exhausted" => Some(CampaignEvent::StoryExhausted),
        "campaign_cleared" => Some(CampaignEvent::CampaignCleared),
        _ => None,
    }
}

fn pending_token(item: &Pending) -> String {
    match item {
        Pending::Adv { id, role } => format!("adv {} {}", surface_hex(id), role_token(*role)),
        Pending::Sadv { id, role } => format!("sadv {} {}", surface_hex(id), role_token(*role)),
        Pending::SexRoom => "sex_room".to_string(),
        Pending::Field { kind } => format!("field {}", kind_token(*kind)),
        Pending::Note(event) => format!("note {}", event_token(event)),
    }
}

fn parse_pending_token(token: &str) -> Result<Pending, String> {
    let malformed = || format!("surface queue item '{token}' is malformed");
    if let Some(rest) = token.strip_prefix("note ") {
        return parse_event_token(rest)
            .map(Pending::Note)
            .ok_or_else(malformed);
    }
    if let Some(kind) = token.strip_prefix("field ") {
        return parse_kind_token(kind)
            .map(|kind| Pending::Field { kind })
            .ok_or_else(malformed);
    }
    if token == "sex_room" {
        return Ok(Pending::SexRoom);
    }
    for (prefix, is_adv) in [("adv ", true), ("sadv ", false)] {
        if let Some(rest) = token.strip_prefix(prefix) {
            let (hex, role) = rest.split_once(' ').ok_or_else(malformed)?;
            let id = surface_unhex(hex).ok_or_else(malformed)?;
            let role = parse_role_token(role).ok_or_else(malformed)?;
            return Ok(if is_adv {
                Pending::Adv { id, role }
            } else {
                Pending::Sadv { id, role }
            });
        }
    }
    Err(malformed())
}

fn current_token(current: &Option<Current>) -> String {
    match current {
        None => "none".to_string(),
        Some(Current::Scene { id, is_adv, role }) => format!(
            "scene {} {} {}",
            surface_hex(id),
            if *is_adv { "adv" } else { "sadv" },
            role_token(*role)
        ),
        Some(Current::SexRoom) => "sex_room".to_string(),
        Some(Current::Battle { kind }) => format!("battle {}", kind_token(*kind)),
    }
}

fn parse_current_token(token: &str) -> Result<Option<Current>, String> {
    let malformed = || format!("surface current '{token}' is malformed");
    match token {
        "none" => return Ok(None),
        "sex_room" => return Ok(Some(Current::SexRoom)),
        _ => {}
    }
    if let Some(kind) = token.strip_prefix("battle ") {
        return parse_kind_token(kind)
            .map(|kind| Some(Current::Battle { kind }))
            .ok_or_else(malformed);
    }
    if let Some(rest) = token.strip_prefix("scene ") {
        let mut parts = rest.split(' ');
        let hex = parts.next().ok_or_else(malformed)?;
        let is_adv = match parts.next() {
            Some("adv") => true,
            Some("sadv") => false,
            _ => return Err(malformed()),
        };
        let role = parts
            .next()
            .and_then(parse_role_token)
            .ok_or_else(malformed)?;
        if parts.next().is_some() {
            return Err(malformed());
        }
        let id = surface_unhex(hex).ok_or_else(malformed)?;
        return Ok(Some(Current::Scene { id, is_adv, role }));
    }
    Err(malformed())
}

/// The seen-set key for a story scene (`A:`/`S:` + id).
fn seen_key(scene: &StoryScene) -> String {
    format!("{}:{}", if scene.is_adv { "A" } else { "S" }, scene.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{AdvRow, SadvRow, Tables, Tri};

    fn tri(text: &str) -> Tri {
        Tri {
            ja: text.to_string(),
            en: text.to_string(),
            zh: text.to_string(),
        }
    }

    /// A synthetic table set carrying the campaign's scene
    /// families in miniature (the queue derivation is what is
    /// under test, not the text).
    fn tables() -> Tables {
        let adv = |id: &str| AdvRow {
            id: id.to_string(),
            text: tri("x"),
            speaker: tri(""),
        };
        let sadv = |id: &str, line_no: i64| SadvRow {
            id: id.to_string(),
            line_no,
            conv: [tri("x"), tri(""), tri("")],
        };
        Tables {
            adv: vec![
                adv("ADV 9001"), // label class — excluded
                adv("ADV 0000"), // label class — excluded
                adv("ADV 1000"),
                adv("ADV 1001"),
                adv("ADV 0011"),
                adv("ADV 0012"),
                adv("ADV 6001"),
                adv("ADV 6005"), // episode 16
                adv("ADV 6006"), // episode 17 — sealed
                adv("ADV 6106"),
            ],
            fadv: vec![],
            handbook: vec![],
            kabe_mes: vec![],
            local_text: vec![],
            skills: vec![],
            mes: vec![],
            prof: vec![],
            sadv: vec![
                sadv("横会話1001", 0),
                sadv("横会話9001", 0), // dream family — not school/story queue
                sadv("横会話6001", 0),
                sadv("横会話6026", 0), // episode 16
                sadv("横会話6036", 0), // episode 17 — sealed
                sadv("横会話F106", 0),
            ],
        }
    }

    #[test]
    fn dream_scene_table_matches_the_source() {
        // Loop 0: identity. Loop 1: 4/7/8. Loop 2: 5/9/6.
        // Loop 3: 10/12/16. Loop 4: only dayIndex 1, scene 13,
        // and only when dream 13 is released.
        let expect: [(u32, u32, u32); 13] = [
            (0, 1, 1),
            (0, 2, 2),
            (0, 3, 3),
            (1, 1, 4),
            (1, 2, 7),
            (1, 3, 8),
            (2, 1, 5),
            (2, 2, 9),
            (2, 3, 6),
            (3, 1, 10),
            (3, 2, 12),
            (3, 3, 16),
            (4, 1, 13),
        ];
        for (loop_n, day_index, scene) in expect {
            assert_eq!(
                dream_scene_num(loop_n, day_index, true),
                scene,
                "loop {loop_n} dayIndex {day_index}"
            );
        }
        assert_eq!(dream_scene_num(4, 2, true), 0);
        assert_eq!(dream_scene_num(4, 3, true), 0);
        assert_eq!(dream_scene_num(4, 1, false), 0);
        assert_eq!(dream_scene_num(5, 1, true), 0);
        assert_eq!(dream_scene_id(13), "横会話9013");
    }

    #[test]
    fn loop5_episode_tables_match_the_source() {
        assert_eq!(loop5_episode_of_sadv("横会話6025"), 14);
        assert_eq!(loop5_episode_of_sadv("横会話6005"), 15);
        assert_eq!(loop5_episode_of_sadv("横会話6035"), 15);
        assert_eq!(loop5_episode_of_sadv("横会話6026"), 16);
        assert_eq!(loop5_episode_of_sadv("横会話6091"), 16);
        assert_eq!(loop5_episode_of_sadv("横会話6006"), 17);
        assert_eq!(loop5_episode_of_sadv("横会話6099"), 17);
        assert_eq!(loop5_episode_of_sadv("横会話6001"), 0);
        assert_eq!(loop5_episode_of_sadv(""), 0);
        // The trailing-A variant keys on its base id.
        assert_eq!(loop5_episode_of_sadv("横会話6026A"), 16);
        assert_eq!(loop5_episode_of_adv(6005), 16);
        assert_eq!(loop5_episode_of_adv(6006), 17);
        assert_eq!(loop5_episode_of_adv(6001), 0);
        assert!(loop5_episode_released(0));
        assert!(loop5_episode_released(16));
        assert!(!loop5_episode_released(17));
    }

    #[test]
    fn queues_exclude_labels_and_sealed_episodes() {
        let t = tables();
        let c = Campaign::new(&t);
        let story_ids: Vec<&str> = c.story.iter().map(|s| s.id.as_str()).collect();
        assert!(story_ids.contains(&"ADV 0011"));
        assert!(story_ids.contains(&"ADV 6005"));
        assert!(story_ids.contains(&"横会話6026"));
        assert!(!story_ids.contains(&"ADV 9001"));
        assert!(!story_ids.contains(&"ADV 0000"));
        assert!(!story_ids.contains(&"ADV 1001")); // intro, not story queue
        assert!(!story_ids.contains(&"ADV 6006")); // sealed ep 17
        assert!(!story_ids.contains(&"横会話6036")); // sealed ep 17
        assert_eq!(Campaign::sealed_scenes(&t).len(), 2);
        // School: the non-dream, non-episode SADV scenes.
        assert!(c.school.contains(&"横会話1001".to_string()));
        assert!(c.school.contains(&"横会話F106".to_string()));
        assert!(!c.school.contains(&"横会話9001".to_string()));
        assert!(!c.school.contains(&"横会話6001".to_string()));
        // Merged order: numeric ascending, SADV before ADV.
        let pos = |id: &str| story_ids.iter().position(|s| *s == id).unwrap();
        assert!(pos("横会話6001") < pos("ADV 6001"));
        assert!(pos("ADV 0011") < pos("横会話6001"));
    }

    /// Drive a campaign through completions until the queue
    /// empties; returns the events produced by this drain.
    fn drain(c: &mut Campaign, out: &mut Vec<CampaignEvent>) -> Vec<CampaignEvent> {
        let mut batch = Vec::new();
        while let Some(ev) = c.take_event() {
            let needs = ev.needs_completion();
            out.push(ev.clone());
            batch.push(ev.clone());
            if needs {
                match ev {
                    CampaignEvent::PlayAdv { .. } | CampaignEvent::PlaySadv { .. } => {
                        c.notify_script_finished()
                    }
                    CampaignEvent::EnterSexRoom => c.notify_sex_room_exited(),
                    CampaignEvent::EnterField { kind } => {
                        // The noise-defeat battle is lost; the
                        // others are won.
                        let victory = kind != BattleKind::NoiseDefeat;
                        c.notify_battle_finished(victory, MAX_HP);
                    }
                    _ => unreachable!(),
                }
            }
        }
        batch
    }

    #[test]
    fn full_campaign_walks_loops_dreams_leaps_to_the_ending() {
        let t = tables();
        let mut c = Campaign::new(&t);
        let mut events: Vec<CampaignEvent> = Vec::new();
        c.begin_new_game(&t);
        drain(&mut c, &mut events);
        // The intro played, in order.
        assert_eq!(
            events[0],
            CampaignEvent::PlayAdv {
                id: "ADV 1000".into()
            }
        );
        assert_eq!(
            events[1],
            CampaignEvent::PlayAdv {
                id: "ADV 1001".into()
            }
        );
        assert!(c.intro_done);

        // Play the campaign: story-first, resting to end each
        // day when the story waits on a later loop, until the
        // ending fires. A generous bound keeps the test
        // finite; the walk must clear well inside it.
        let mut steps = 0;
        while !c.is_cleared() && steps < 4000 {
            steps += 1;
            c.act(Activity::Story);
            let batch = drain(&mut c, &mut events);
            let progressed = batch.iter().any(|e| e.needs_completion());
            if !progressed {
                c.act(Activity::Rest);
                let batch = drain(&mut c, &mut events);
                assert!(
                    !batch.is_empty() || c.is_cleared(),
                    "campaign stalled at step {steps}: {}",
                    c.status_line()
                );
            }
        }
        assert!(c.is_cleared(), "campaign never cleared: {}", c.status_line());
        assert_eq!(c.machine().loop_counter, LOOP5_LOOP);
        // Every dream scene family fired along the way, and
        // every leap but the last was a day-6 forced battle.
        let dreams = events
            .iter()
            .filter(|e| matches!(e, CampaignEvent::Dream { .. }))
            .count();
        assert!(dreams >= 10, "only {dreams} dream events fired");
        let leaps = events
            .iter()
            .filter(|e| matches!(e, CampaignEvent::Leaped { .. }))
            .count();
        assert_eq!(leaps, 4);
        // The sealed episode never played.
        assert!(!events.iter().any(|e| matches!(e,
            CampaignEvent::PlayAdv { id } if id == "ADV 6006")));
        // All released story scenes played.
        let (played, total) = c.story_progress();
        assert_eq!(played, total);
    }

    #[test]
    fn episode_scenes_wait_for_loop4() {
        let t = tables();
        let mut c = Campaign::new(&t);
        c.begin_new_game(&t);
        let mut events = Vec::new();
        drain(&mut c, &mut events);
        // Play every non-gated story scene at loop 0.
        loop {
            c.act(Activity::Story);
            let batch = drain(&mut c, &mut events);
            if !batch.iter().any(|e| e.needs_completion()) {
                break;
            }
        }
        // ADV 6005 / 横会話6026 (episode 16) have NOT played.
        assert!(!events.iter().any(|e| matches!(e,
            CampaignEvent::PlayAdv { id } if id == "ADV 6005")));
        assert!(!events.iter().any(|e| matches!(e,
            CampaignEvent::PlaySadv { id } if id == "横会話6026")));
        // And the story activity now reports exhaustion.
        c.act(Activity::Story);
        let ev = c.take_event();
        assert_eq!(ev, Some(CampaignEvent::StoryExhausted));
    }

    #[test]
    fn day_zero_ends_in_dream_scene_9001() {
        let t = tables();
        let mut c = Campaign::new(&t);
        c.begin_new_game(&t);
        let mut events = Vec::new();
        drain(&mut c, &mut events);
        events.clear();
        c.act(Activity::Rest);
        drain(&mut c, &mut events);
        assert!(events.contains(&CampaignEvent::Dream {
            scene_num: 1,
            event_id: 1
        }));
        assert!(events.contains(&CampaignEvent::PlaySadv {
            id: "横会話9001".into()
        }));
        assert!(c.machine().career.dream_seen[1]);
        assert_eq!(c.machine().loop_day, 1);
        // The morning after: the surface is sent back Home.
        assert_eq!(
            events.last(),
            Some(&CampaignEvent::GoHome),
            "a finished dream returns the surface Home: {events:?}"
        );
    }

    #[test]
    fn save_round_trip_restores_the_campaign() {
        let t = tables();
        let mut c = Campaign::new(&t);
        c.begin_new_game(&t);
        let mut events = Vec::new();
        drain(&mut c, &mut events);
        // Advance a few days and play some story.
        for _ in 0..3 {
            c.act(Activity::Story);
            drain(&mut c, &mut events);
            c.act(Activity::Rest);
            drain(&mut c, &mut events);
        }
        let state = c.to_game_state();
        let back = Campaign::from_game_state(&state, &t);
        assert_eq!(back.machine().loop_counter, c.machine().loop_counter);
        assert_eq!(back.machine().loop_day, c.machine().loop_day);
        assert_eq!(back.machine().loop_time, c.machine().loop_time);
        assert_eq!(back.machine().cycle.magic_key, c.machine().cycle.magic_key);
        assert_eq!(back.machine().career, c.machine().career);
        assert_eq!(back.story_progress(), c.story_progress());
        assert_eq!(back.is_cleared(), c.is_cleared());
        assert!(back.is_started());
    }

    #[test]
    fn battles_are_live_and_scaled() {
        let t = tables();
        let c = Campaign::new(&t);
        let field = c.make_battle(BattleKind::Field);
        assert!(!field.is_over());
        assert_eq!(field.enemies().len(), 2);
        let noise = c.make_battle(BattleKind::NoiseDefeat);
        // The noise-defeat battle kills a full-health party
        // under auto-deploy in bounded ticks.
        let mut b = noise;
        let mut ticks = 0;
        while !b.is_over() && ticks < 10_000 {
            for i in 0..4 {
                let _ = b.deploy_hand(i);
            }
            b.tick();
            ticks += 1;
        }
        assert!(b.is_defeat(), "noise battle must be a defeat");
        let dungeon = c.make_battle(BattleKind::LastDungeon);
        let mut b = dungeon;
        let mut ticks = 0;
        while !b.is_over() && ticks < 100_000 {
            for i in 0..4 {
                let _ = b.deploy_hand(i);
            }
            b.tick();
            ticks += 1;
        }
        assert!(b.is_victory(), "last dungeon must be winnable");
    }
}
