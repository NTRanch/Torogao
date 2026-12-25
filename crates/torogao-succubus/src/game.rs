//! Headless game simulation for the Succubus Successor playable
//! build (Leg C), at full parity scope after the 2026-12-24
//! parity cures C1–C10. All rendering lives in `play_main.rs`;
//! this module is the deterministic, testable game: title →
//! five-chapter campaign traversal → combat (player damage,
//! death, enemy attacks) → charm/extract scenes → dialogue
//! (all 60 recovered groups reachable) → items/upgrades/shop →
//! save/load with autosave and backups.
//!
//! Value provenance, stated once and true everywhere below:
//! - Enemy HP/ATK/speed tuning comes from the recovered STATS
//!   rows (`torogao_succubus_core::values::stats_rows`), except
//!   rows whose ATK is the recovered 9999 sentinel, which are
//!   excluded from playable spawns (named here, not hidden).
//! - The player sheet is RECOVERED (parity cure C1, mined
//!   2026-12-24 from the R1 PlayMaker FSM layer, 17,433
//!   payloads; MINING-C1 report in the parity seat): base
//!   MaxHP 60 / ATK 2, the Healthy-FSM growth formula, contact
//!   damage = enemy ATK × difficulty scale on a 1.2 s cadence,
//!   1.2 s invincibility, 0.48 s hit-stun, knockback 4.8,
//!   knock-out death with external revive (no game-over
//!   screen exists in the original), pod heal = MaxHP ×
//!   Cure% / 100 at 1 MP, weapon damage = StatsATK × pod
//!   multiplier (5/6/6, adjacency attribution), OverSkills
//!   gated on CP ≥ 1.0. The recovered constants live in core
//!   `values` as `PLAYER_*` / `POD_*`.
//! - Extract thresholds, milestones, achievements, skins,
//!   dialogue wiring, soul-mark totals (24), upgrade maxima
//!   (20/13/3/9) and the R18 buckets are the recovered /
//!   measured values in the core crate.
//! - What remains ESTATE design is named `ESTATE_*` or called
//!   out inline: gravity, the stage's platform/gate population
//!   until the C3 tile extraction lands in `world_data`, boss
//!   HP scaling, shop prices, side-dialogue placement, and the
//!   per-sigil soul levels the build reads off its mark counts
//!   (core `player_max_hp` / `player_stats_atk`).

use torogao_succubus_core::audio;
use torogao_succubus_core::values::{
    DIFFICULTY_HP_SCALE_NORMAL, PLAYER_BASE_ATK, PLAYER_CP_BUFF, PLAYER_CURE_PERCENT,
    PLAYER_DASH_SP, PLAYER_DASH_SPEED, PLAYER_DASH_TIME, PLAYER_FUCK_MULTIPLY,
    PLAYER_HIT_STUN_SECONDS, PLAYER_IMPACT_MULTIPLY, PLAYER_INVINCIBLE_SECONDS, PLAYER_JUMP_FORCE,
    PLAYER_KNOCKBACK, PLAYER_KNOCKDOWN_LIFT, PLAYER_KNOCKDOWN_MULT_SIDE,
    PLAYER_KNOCKDOWN_MULT_ZERO, PLAYER_KNOCKDOWN_RISE_SECONDS, PLAYER_KNOCKDOWN_SECONDS,
    PLAYER_MAX_SP, PLAYER_WALK_SPEED, POD_FAN_MULT, POD_SHOT_MULT, POD_SWORD_MULT, StatsRow,
    WEAPON_BULLET_SPEED, WEAPON_INTERVAL_SECONDS, common_stats_row, stats_rows,
};
use torogao_succubus_core::{
    CoreError, EnemyClass, GameState, SOUL_MARK_TOTAL, SaveStore, Settings, UpgradeTrack,
    VoiceChannel,
};

use crate::world_data;

/// The seven named areas of record (BGM geography + Tilemap
/// world), in traversal order.
pub const AREAS: [&str; 7] = [
    "Castle",
    "Forest",
    "Canyon",
    "Village",
    "Wilderness",
    "Shop",
    "Lobby",
];
/// ESTATE_LAYOUT: world width per area, pixels.
pub const AREA_W: f32 = 1600.0;
/// Ground height (y of the ground surface), pixels.
pub const GROUND_Y: f32 = 600.0;
/// Fixed simulation step (the presentation target is 60 FPS).
pub const DT: f32 = 1.0 / 60.0;
/// The stage renders 1 world unit = 100 px; recovered speeds
/// are world units per second.
pub const PX_PER_UNIT: f32 = 100.0;

/// Seconds → fixed-step ticks at 60 FPS.
pub fn ticks(seconds: f32) -> u32 {
    (seconds * 60.0).round() as u32
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Weapon {
    Shot,
    Sword,
    Fan,
}

impl Weapon {
    pub fn next(self) -> Weapon {
        match self {
            Weapon::Shot => Weapon::Sword,
            Weapon::Sword => Weapon::Fan,
            Weapon::Fan => Weapon::Shot,
        }
    }
    /// RECOVERED pod multiplier over StatsATK (mining §4.3).
    pub fn mult(self) -> u32 {
        match self {
            Weapon::Shot => POD_SHOT_MULT,
            Weapon::Sword => POD_SWORD_MULT,
            Weapon::Fan => POD_FAN_MULT,
        }
    }
    /// RECOVERED fire interval, ticks (mining §4.4:
    /// Time_ATKStunned multiples 0.14 / 0.56 / 0.28 s).
    pub fn interval_ticks(self) -> u32 {
        let s = match self {
            Weapon::Shot => WEAPON_INTERVAL_SECONDS[0],
            Weapon::Fan => WEAPON_INTERVAL_SECONDS[1],
            Weapon::Sword => WEAPON_INTERVAL_SECONDS[2],
        };
        ticks(s).max(1)
    }
    pub fn name(self) -> &'static str {
        match self {
            Weapon::Shot => "Shot",
            Weapon::Sword => "Sword",
            Weapon::Fan => "Fan",
        }
    }
}

/// RECOVERED OverSkill damage multipliers over StatsATK
/// (mining §4.5: the overskill hitbox STATS sit in the pod
/// census's 4–10 envelope; the per-skill picks inside that
/// envelope are the estate's, named here).
pub const OVERSKILL_CANNON_MULT: u32 = 10;
pub const OVERSKILL_BIGFAN_MULT: u32 = 8;
pub const OVERSKILL_CLAYMORE_MULT: u32 = 10;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EnemyState {
    Active,
    /// Charm reached 100: extractable.
    Charmed,
    /// HP reached 0: downed, extractable (defeat extract).
    Downed,
    Extracted,
}

/// Enemy combat behaviour (parity cure C2). The recovered
/// tuning the modes run on: patrol at the row's walk speed,
/// chase at the row's ATKMoveSpeed, strike damage = the row's
/// ATK through the HitPlayer formula. Wind-up/strike/recover
/// durations are estate pacing over the recovered
/// Time_ATKStunned family.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EnemyMode {
    Patrol,
    Chase,
    Windup(u32),
    Recover(u32),
}

#[derive(Clone, Debug)]
pub struct Enemy {
    pub class: EnemyClass,
    pub x: f32,
    pub hp: i64,
    /// HP at spawn (front-end HP-bar fraction).
    pub spawn_hp: i64,
    pub atk: i64,
    pub speed: f32,
    pub atk_move_speed: f32,
    pub exp: i64,
    pub charm: u32,
    pub state: EnemyState,
    pub home_x: f32,
    pub dir: f32,
    pub mode: EnemyMode,
    /// Ticks until this enemy may apply contact damage again
    /// (the recovered 1.2 s HitPlayer cadence).
    pub contact_cd: u32,
    pub is_boss: bool,
    /// Dash serial at which this enemy last took dash-impact.
    pub impacted_dash: u64,
}

impl Enemy {
    fn spawn(class: EnemyClass, x: f32, row: StatsRow) -> Enemy {
        let hp = (row.max_hp.max(1) as f32 * DIFFICULTY_HP_SCALE_NORMAL) as i64;
        Enemy {
            class,
            x,
            hp,
            spawn_hp: hp,
            atk: row.atk.max(0),
            speed: row.walk_speed.abs().max(0.4),
            atk_move_speed: row.atk_move_speed.abs(),
            exp: row.exp.max(0),
            charm: 0,
            state: EnemyState::Active,
            home_x: x,
            dir: -1.0,
            mode: EnemyMode::Patrol,
            contact_cd: 0,
            is_boss: false,
            impacted_dash: 0,
        }
    }
}

/// Recovered STATS rows usable for playable spawns: positive
/// HP, and ATK below the recovered 9999 sentinel.
pub fn playable_stats_rows() -> Vec<StatsRow> {
    stats_rows()
        .into_iter()
        .filter(|r| r.max_hp > 0 && r.atk >= 0 && r.atk < 9999)
        .collect()
}

/// The tuning row for an enemy class. Soldier/Rookie use the
/// most common recovered row; the other classes use the
/// strongest non-sentinel recovered rows, in recovered order —
/// the assignment is the estate's, the numbers are recovered.
pub fn class_row(class: EnemyClass) -> StatsRow {
    let common = common_stats_row();
    let rows = playable_stats_rows();
    match class {
        EnemyClass::Soldier | EnemyClass::Rookie => common,
        EnemyClass::Orc => rows.iter().copied().max_by_key(|r| r.atk).unwrap_or(common),
        EnemyClass::Elf => rows
            .iter()
            .copied()
            .filter(|r| r.max_hp >= 24)
            .max_by_key(|r| r.count)
            .unwrap_or(common),
        EnemyClass::Elite => rows
            .iter()
            .copied()
            .filter(|r| r.exp > 0)
            .max_by_key(|r| r.max_hp)
            .unwrap_or(common),
        EnemyClass::Demon => rows
            .iter()
            .copied()
            .filter(|r| r.exp > 0)
            .max_by_key(|r| r.atk)
            .unwrap_or(common),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Input {
    pub left: bool,
    pub right: bool,
    pub down: bool,
    pub jump: bool,
    pub dash: bool,
    pub attack: bool,
    pub extract: bool,
    /// Pod cure (C9): heal for 1 MP.
    pub heal: bool,
    /// OverSkill trigger (C9): fires at CP ≥ 1.0.
    pub skill: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Title,
    Stage,
    Dialogue,
    Done,
}

/// A sounded cue emitted by the simulation for the front-end's
/// audio engine (R3 wiring, 2026-12-21). Names are the decoded
/// banks' own subsound names, resolved through
/// `torogao_succubus_core::audio`. The sim stays deterministic
/// and device-free: it emits cues into `Game::cues`; sounding
/// them is the front-end's business. Cues never enter the
/// autoplay transcript, so the playthrough record is unchanged.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cue {
    /// Start (or change) the looping area BGM; None stops it.
    Bgm(Option<&'static str>),
    /// One-shot sound effect, by subsound name.
    Se(&'static str),
    /// Voice line, by subsound name. A new Voice cue stops the
    /// previous one: the core's exclusive voice channel, sounded.
    Voice(&'static str),
    /// Mixer snapshot change (parity cure C6): "GameSex" for
    /// the extract scene, "Base" on return — the recovered
    /// routing model's two stage-relevant snapshots.
    Snapshot(&'static str),
}

/// Push an exact-name SE cue if the name resolves in the
/// decoded index (the key names are pinned by tests).
fn cue_se(cues: &mut Vec<Cue>, name: &str) {
    if let Some(e) = audio::audio_entry(name) {
        cues.push(Cue::Se(e.name));
    }
}

/// Push a deterministic in-family SE cue (an ESTATE pick
/// inside the family's recovered membership).
fn cue_se_pick(cues: &mut Vec<Cue>, prefix: &str, pick: u32) {
    if let Some(e) = audio::family_pick(prefix, pick as usize) {
        cues.push(Cue::Se(e.name));
    }
}

/// Dialogue playback over one recovered wiring group. Text is
/// supplied by the front-end (seat text when loaded, estate
/// fallback lines otherwise); the wiring — speakers, emotes,
/// voice flags — is the recovered layer's.
pub struct Dialogue {
    pub group_index: usize,
    pub line_index: usize,
    pub texts: Vec<String>,
    pub voice: VoiceChannel,
    pub finished: bool,
    /// The sounded voice cue for the current line, resolved by
    /// speaker family in core `audio` (an ESTATE pick inside
    /// the recovered CV family; the GUID-exact pick is the
    /// named R3 residual). The Game drains this into its cue
    /// outbox; None = the line is modelled-only (unvoiced, or
    /// the speaker has no CV family of their own).
    pub pending_voice: Option<&'static str>,
}

impl Dialogue {
    pub fn new(group_index: usize, texts: Vec<String>) -> Dialogue {
        let mut d = Dialogue {
            group_index,
            line_index: 0,
            texts,
            voice: VoiceChannel::new(),
            finished: false,
            pending_voice: None,
        };
        d.on_line();
        d
    }
    fn group(&self) -> &'static torogao_succubus_core::values::GroupWire {
        &torogao_succubus_core::values::DIALOG_WIRING[self.group_index]
    }
    pub fn wire(&self) -> Option<&'static torogao_succubus_core::values::LineWire> {
        self.group().lines.get(self.line_index)
    }
    pub fn text(&self) -> &str {
        self.texts
            .get(self.line_index)
            .map(|s| s.as_str())
            .unwrap_or("")
    }
    /// The group's CG type (0 = not a CG group; 1..=7 selects
    /// the CG skeleton, parity cure C5).
    pub fn cg_type(&self) -> i32 {
        self.group().cg_type
    }
    /// The DIALOG_TITLE_TYPE of the group (campaign key).
    pub fn title_type(&self) -> i32 {
        self.group().title_type
    }
    fn on_line(&mut self) {
        // Exclusive voice channel semantics: a wired voice line
        // stops the channel's current line. The event id stays
        // the estate's modelling id in the core routing layer;
        // the SOUNDED cue is the name-side resolution in core
        // `audio`. Since the Act 1 re-point (2026-12-24) that
        // resolution is GUID-exact: `voice_cue_exact` over the
        // strings-bank-resolved table. (R3 state, superseded:
        // the speaker's CV family picked by line index, the
        // GUID-exact pick then unrecovered.) A has-voice line
        // whose event is one of the nine named in
        // `LINE_VOICE_UNSHIPPED` sounds nothing — its audio is
        // not in the shipped bank.
        self.pending_voice = None;
        if let Some(w) = self.wire() {
            if w.has_voice {
                let id = 6001 + (self.group_index as u32) * 16 + self.line_index as u32 % 16;
                self.voice.play(id);
                self.pending_voice =
                    audio::voice_cue_exact(self.group_index, self.line_index).map(|e| e.name);
            }
        }
    }
    /// Advance one line; returns true when the group is done.
    pub fn advance(&mut self) -> bool {
        if self.finished {
            return true;
        }
        self.line_index += 1;
        if self.line_index >= self.group().lines.len() {
            self.finished = true;
            return true;
        }
        self.on_line();
        false
    }
}

/// The prologue dialogue group (`DIALOG_WIRING` index 1):
/// the group whose lines are the `Prologue_*` events.
pub const PROLOGUE_DIALOGUE_GROUP: usize = 1;

/// Resolve a campaign title (DIALOG_TITLE_TYPE ordinal) to
/// its wiring group index. Resolution is by the group's own
/// title_type, never by index — the recovered table carries
/// two groups whose index and title disagree (39 ↔ 40).
pub fn group_for_title(title: i32) -> Option<usize> {
    torogao_succubus_core::values::DIALOG_WIRING
        .iter()
        .position(|g| g.title_type == title)
}

/// One campaign beat: a dialogue group, or a boss encounter
/// whose room group plays first and whose defeat group (a CG
/// group) plays when the boss is extracted.
#[derive(Clone, Copy, Debug)]
pub enum Beat {
    Dialogue(i32),
    Boss {
        room_title: i32,
        defeat_title: i32,
        class: EnemyClass,
        bgm: &'static str,
    },
}

/// The campaign: prologue + four chapters, sequenced by the
/// recovered DIALOG_TITLE_TYPE order (parity cure C4). Boss
/// classes/BGMs: chapter 1's defeat voices are the Orc family's
/// (recovered in the strings bank); the other chapters' boss
/// classes and the four boss themes' assignment are the
/// estate's, named here.
pub struct Chapter {
    pub name: &'static str,
    /// World span [start, end) the chapter's beats spread over.
    pub span: (f32, f32),
    pub beats: &'static [Beat],
}

pub const CHAPTERS: [Chapter; 5] = [
    Chapter {
        name: "Prologue",
        span: (0.0, AREA_W),
        beats: &[
            Beat::Dialogue(1),  // Prologue_Opening
            Beat::Dialogue(2),  // Prelude_MeetTheBrave
            Beat::Dialogue(3),  // Prologue_SalomeDefeat
            Beat::Dialogue(27), // Prologue_ToSomeone
        ],
    },
    Chapter {
        name: "Chapter 1",
        span: (0.0, AREA_W * 2.0),
        beats: &[
            Beat::Dialogue(4),  // Chapter1_CityAlley
            Beat::Dialogue(5),  // CityAlleyGoHome
            Beat::Dialogue(6),  // CityAlleyStreet
            Beat::Dialogue(7),  // CityAlleyHeir
            Beat::Dialogue(8),  // CityAlleyWitch
            Beat::Dialogue(9),  // WitchHouse
            Beat::Dialogue(10), // WitchHouseCG (CG 1)
            Beat::Dialogue(11), // WitchHouseCrow
            Beat::Boss {
                room_title: 12,
                defeat_title: 13,
                class: EnemyClass::Orc,
                bgm: "BGM_Boss_1_David",
            },
            Beat::Dialogue(28), // Ch1_WitchHouseCGEnd
            Beat::Dialogue(14), // ExitBossRoom
        ],
    },
    Chapter {
        name: "Chapter 2",
        span: (AREA_W * 2.0, AREA_W * 4.0),
        beats: &[
            Beat::Boss {
                room_title: 15,
                defeat_title: 16,
                class: EnemyClass::Elite,
                bgm: "BGM_Boss_1_Oberon",
            },
            Beat::Dialogue(29), // Ch2_DefeatBoss
            Beat::Dialogue(17), // Ch2_ExitBossRoom
        ],
    },
    Chapter {
        name: "Chapter 3",
        span: (AREA_W * 4.0, AREA_W * 6.0),
        beats: &[
            Beat::Dialogue(18), // Ch3_BossRoom
            Beat::Boss {
                room_title: 19,
                defeat_title: 20,
                class: EnemyClass::Demon,
                bgm: "BGM_Boss_1_Shalumi",
            },
            Beat::Dialogue(37), // Ch3_DefeatBoss
        ],
    },
    Chapter {
        name: "Chapter 4",
        span: (AREA_W * 6.0, AREA_W * 7.0),
        beats: &[
            Beat::Dialogue(21), // Ch4_SalomeStatue
            Beat::Boss {
                room_title: 22,
                defeat_title: 26,
                class: EnemyClass::Elite,
                bgm: "BGM_Boss_2",
            },
            Beat::Dialogue(23), // Ch4_HereticGod
            Beat::Dialogue(24), // HereticGodFight
            Beat::Dialogue(25), // HereticGodFight2
            Beat::Dialogue(55), // UI_EndTheStory_T
        ],
    },
];

/// Side dialogue points (estate placement, recovered groups):
/// villager talks in the Village, Salome talks at the Shop,
/// the first GreatDick meeting in the Lobby. Interacting near
/// a point opens the next unplayed group of its sequence, so
/// every one of the 60 groups is reachable in play (C4).
pub struct SidePoint {
    pub x: f32,
    pub titles: &'static [i32],
    pub next: usize,
}

fn side_points() -> Vec<SidePoint> {
    let village = AREA_W * 3.0;
    let shop = AREA_W * 5.0;
    let lobby = AREA_W * 6.0;
    vec![
        SidePoint {
            x: village + 300.0,
            titles: &[30, 31, 32, 33, 34, 35, 36, 39],
            next: 0,
        },
        SidePoint {
            x: shop + 300.0,
            titles: &[
                40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 56, 57, 58, 59,
            ],
            next: 0,
        },
        SidePoint {
            x: lobby + 300.0,
            titles: &[38],
            next: 0,
        },
    ]
}

/// An in-progress extract scene (parity cure C6): the sim
/// freezes combat for the scene's duration, sounds the
/// GameSex snapshot and the recovered SE_Sex / CV_CG families,
/// and lands the extract (record, EXP, soul mark) at its end.
pub struct ExtractScene {
    pub enemy: usize,
    pub ticks_left: u32,
    pub class: EnemyClass,
}

/// ESTATE scene duration (the recovered HScene clips run
/// 0.33–6.67 s; the build's single scene length is its own).
pub const EXTRACT_SCENE_TICKS: u32 = 180;

/// A floating combat number for the front-end (the recovered
/// DamageNumbers preference gates their display).
pub struct FloatText {
    pub x: f32,
    pub y: f32,
    pub text: String,
    pub ticks: u32,
}

/// An item pickup in the world (estate placement of the
/// recovered item set, parity cure C8).
pub struct ItemPickup {
    pub item: &'static str,
    pub x: f32,
    pub taken: bool,
}

fn item_pickups() -> Vec<ItemPickup> {
    let at = |area: usize, off: f32| area as f32 * AREA_W + off;
    vec![
        ItemPickup {
            item: "HeartCrystal",
            x: at(0, 700.0),
            taken: false,
        },
        ItemPickup {
            item: "HandFan",
            x: at(1, 900.0),
            taken: false,
        },
        ItemPickup {
            item: "HardLeatherBoots",
            x: at(2, 800.0),
            taken: false,
        },
        ItemPickup {
            item: "PowerCrystal",
            x: at(2, 1200.0),
            taken: false,
        },
        ItemPickup {
            item: "HealCrystal",
            x: at(3, 700.0),
            taken: false,
        },
        ItemPickup {
            item: "WindSpiritAmulet",
            x: at(4, 900.0),
            taken: false,
        },
        ItemPickup {
            item: "AmplifyCrystal",
            x: at(4, 1300.0),
            taken: false,
        },
        ItemPickup {
            item: "RainbowGem",
            x: at(5, 1100.0),
            taken: false,
        },
        ItemPickup {
            item: "NecklaceOfCourage",
            x: at(6, 900.0),
            taken: false,
        },
    ]
}

/// ESTATE shop prices in EXP (the Witch's exchange currency in
/// the recovered text loop; per-track prices are the build's).
pub fn shop_price(track: UpgradeTrack) -> u32 {
    match track {
        UpgradeTrack::Heart => 300,
        UpgradeTrack::Power => 300,
        UpgradeTrack::Healing => 400,
        UpgradeTrack::Boost => 500,
    }
}

/// ESTATE EXP cost of one Amplify processing at the Witch
/// (the recovered loop charges EXP + the crystal itself).
pub const AMPLIFY_PROCESS_EXP: u32 = 100;

/// What the campaign is waiting on, if anything.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pending {
    None,
    /// A dialogue beat's group is playing.
    Dialogue,
    /// A boss beat's room group is playing; the boss spawns
    /// when it ends.
    BossRoom,
    /// The boss is live; its extract opens the defeat group.
    BossFight,
    /// The boss defeat group is playing.
    BossDefeat,
}

pub struct Game {
    pub screen: Screen,
    pub state: GameState,
    pub player_x: f32,
    pub player_y: f32,
    pub vx: f32,
    pub vy: f32,
    pub facing: f32,
    pub on_ground: bool,
    pub hp: u32,
    /// SP (recovered sheet: max 100 base, dash costs 60,
    /// regen +1 per Time_ReSP tick).
    pub sp: u32,
    /// MP (pod-cure currency: max = 1 + Heal Crystals).
    pub mp: u32,
    /// CP (OverSkill gauge, 0..=1; gains on damage taken).
    pub cp: f32,
    pub weapon: Weapon,
    pub skin_id: u32,
    pub enemies: Vec<Enemy>,
    /// x, y, vx (px/tick), family, damage-multiplier override
    /// (0 = the family's own pod multiplier).
    pub projectiles: Vec<(f32, f32, f32, Weapon, u32)>,
    pub dialogue: Option<Dialogue>,
    /// A dialogue the sim asks the front-end to open: set by
    /// campaign beats and side points, serviced by the
    /// front-end (or autoplay) calling `open_dialogue`. The
    /// sim cannot open dialogue itself — the seat's line
    /// texts live outside it.
    pub dialogue_request: Option<usize>,
    /// Sounded-cue outbox (R3): the sim appends, the front-end
    /// drains and sounds. Never read by the sim itself, so the
    /// deterministic transcripts are untouched by it.
    pub cues: Vec<Cue>,
    /// Campaign position (parity cure C4).
    pub chapter: usize,
    pub beat_index: usize,
    pending: Pending,
    beat_fired: bool,
    boss: Option<usize>,
    pub side_points: Vec<SidePoint>,
    side_dialogue: Option<usize>,
    pub pickups: Vec<ItemPickup>,
    pub platforms: Vec<world_data::Platform>,
    pub gates: Vec<world_data::Gate>,
    pub burnables: Vec<world_data::Burnable>,
    /// The in-progress extract scene (C6), if any.
    pub extract_scene: Option<ExtractScene>,
    /// Floating combat numbers for the front-end.
    pub floaters: Vec<FloatText>,
    /// The preference set (C10); the front-end owns its screen
    /// and persistence file, the sim reads the live values.
    pub settings: Settings,
    /// The Witch shop overlay state (C8): while open the sim
    /// pauses and the front-end drives `buy_upgrade` /
    /// `process_amplify`.
    pub shop_open: bool,
    last_area: usize,
    swing: u64,
    pub save_store: SaveStore,
    pub save_dir: Option<std::path::PathBuf>,
    pub last_save_error: Option<CoreError>,
    pub extracts_this_stage: u32,
    attack_cooldown: u32,
    pub iframes: u32,
    stun_ticks: u32,
    knockdown_ticks: u32,
    kb_vx: f32,
    /// Ticks the knockback velocity is sustained for
    /// (recovered: the original sets the velocity once and
    /// the reaction state waits — no decay).
    kb_ticks: u32,
    dead_ticks: u32,
    pub dash_ticks: u32,
    dash_serial: u64,
    jumps_used: u32,
    jump_cut: bool,
    prev_jump: bool,
    drop_timer: u32,
    standing_platform: Option<usize>,
    sp_acc: f32,
    courage_ticks: u32,
    heartbeat_cd: u32,
}

impl Game {
    pub fn new() -> Game {
        let enemies = world_data::spawns()
            .into_iter()
            .map(|(area, class, off)| {
                Enemy::spawn(class, area as f32 * AREA_W + off, class_row(class))
            })
            .collect();
        let mut st = GameState::new();
        let max_hp = st.player_max_hp();
        st.set_hp(max_hp);
        let mp = st.player_max_mp();
        Game {
            screen: Screen::Title,
            state: st,
            player_x: 80.0,
            player_y: GROUND_Y,
            vx: 0.0,
            vy: 0.0,
            facing: 1.0,
            on_ground: true,
            hp: max_hp,
            sp: PLAYER_MAX_SP,
            mp,
            cp: 0.0,
            weapon: Weapon::Shot,
            skin_id: 1, // the one default-unlocked recovered skin row
            enemies,
            projectiles: Vec::new(),
            dialogue: None,
            dialogue_request: None,
            cues: Vec::new(),
            chapter: 0,
            beat_index: 0,
            pending: Pending::None,
            beat_fired: false,
            boss: None,
            side_points: side_points(),
            side_dialogue: None,
            pickups: item_pickups(),
            platforms: world_data::platforms(),
            gates: world_data::gates(),
            burnables: world_data::burnables(),
            extract_scene: None,
            floaters: Vec::new(),
            settings: Settings::default(),
            shop_open: false,
            last_area: 0,
            swing: 0,
            save_store: SaveStore::new("estate-analogue-key"),
            save_dir: None,
            last_save_error: None,
            extracts_this_stage: 0,
            attack_cooldown: 0,
            iframes: 0,
            stun_ticks: 0,
            knockdown_ticks: 0,
            kb_vx: 0.0,
            kb_ticks: 0,
            dead_ticks: 0,
            dash_ticks: 0,
            dash_serial: 0,
            jumps_used: 0,
            jump_cut: false,
            prev_jump: false,
            drop_timer: 0,
            standing_platform: None,
            sp_acc: 0.0,
            courage_ticks: 0,
            heartbeat_cd: 0,
        }
    }

    pub fn area_index(&self) -> usize {
        ((self.player_x / AREA_W) as usize).min(AREAS.len() - 1)
    }
    pub fn area_name(&self) -> &'static str {
        AREAS[self.area_index()]
    }
    pub fn world_width() -> f32 {
        AREA_W * AREAS.len() as f32
    }
    pub fn max_hp(&self) -> u32 {
        self.state.player_max_hp()
    }
    pub fn max_mp(&self) -> u32 {
        self.state.player_max_mp()
    }
    /// The current beat's trigger x within the chapter span.
    pub fn beat_trigger_x(&self) -> Option<f32> {
        let ch = &CHAPTERS[self.chapter];
        if self.beat_index >= ch.beats.len() {
            return None;
        }
        let (start, end) = ch.span;
        let n = ch.beats.len() as f32;
        Some(start + (self.beat_index as f32 + 1.0) * (end - start) / (n + 1.0))
    }
    pub fn current_beat(&self) -> Option<Beat> {
        CHAPTERS[self.chapter].beats.get(self.beat_index).copied()
    }
    /// The live boss enemy, if a boss fight is running.
    pub fn boss_enemy(&self) -> Option<&Enemy> {
        self.boss.map(|i| &self.enemies[i])
    }
    fn sync_hp_stat(&mut self) {
        let m = self.max_hp();
        self.state.set_hp(m);
        if self.hp > m {
            self.hp = m;
        }
    }

    /// Title → stage. Starting a run is the estate analogue of
    /// the original's initial load pass: it marks the save
    /// store loaded, after which saves are accepted. Before
    /// this call, `save` is refused (SaveBeforeLoad), as
    /// measured in the original.
    pub fn start_run(&mut self) {
        self.save_store.mark_loaded();
        self.state.prologue_started = true;
        self.screen = Screen::Stage;
        self.state.visit_area(AREAS[0], &AREAS);
        self.last_area = self.area_index();
        if let Some(e) = audio::area_bgm(self.area_name()) {
            self.cues.push(Cue::Bgm(Some(e.name)));
        }
        cue_se(&mut self.cues, "SE_UI_TitleStart");
    }

    pub fn open_dialogue(&mut self, group_index: usize, texts: Vec<String>) {
        let mut d = Dialogue::new(group_index, texts);
        if let Some(name) = d.pending_voice.take() {
            self.cues.push(Cue::Voice(name));
        }
        self.dialogue = Some(d);
        self.screen = Screen::Dialogue;
    }

    pub fn save(&mut self, slot: u32) -> Result<(), CoreError> {
        match self.save_store.save(slot, &self.state) {
            Ok(()) => {
                self.last_save_error = None;
                if let (Some(dir), Some(raw)) = (&self.save_dir, self.save_store.raw_slot(slot)) {
                    let raw = raw.to_string();
                    let _ = std::fs::create_dir_all(dir);
                    let path = dir.join(format!("save_slot_{slot}.txt"));
                    // SaveBackup analogue (C10): the previous
                    // generation rotates to a .bak file before
                    // the overwrite — one generation deep, as
                    // the original's runner keeps.
                    if path.exists() {
                        let _ = std::fs::copy(&path, dir.join(format!("save_slot_{slot}.bak.txt")));
                    }
                    let _ = std::fs::write(path, raw);
                }
                Ok(())
            }
            Err(e) => {
                self.last_save_error = Some(e);
                Err(e)
            }
        }
    }

    pub fn load(&mut self, slot: u32) -> Result<(), CoreError> {
        // File first (the estate slot file), store second.
        if let Some(dir) = &self.save_dir {
            let path = dir.join(format!("save_slot_{slot}.txt"));
            if let Ok(raw) = std::fs::read_to_string(&path) {
                let st = self.save_store.load_raw(&raw)?;
                self.apply_loaded(st);
                return Ok(());
            }
        }
        let st = self.save_store.load(slot)?;
        self.apply_loaded(st);
        Ok(())
    }

    fn apply_loaded(&mut self, st: GameState) {
        self.state = st;
        // Stage-entry semantics (recovered IntoStage): a load
        // enters the stage at full HP; the campaign resumes
        // at the highest completed chapter's successor.
        self.chapter = (self.state.chapter_cleared as usize).min(CHAPTERS.len() - 1);
        self.beat_index = 0;
        self.beat_fired = false;
        self.pending = Pending::None;
        self.hp = self.max_hp();
        self.mp = self.max_mp();
        self.sp = PLAYER_MAX_SP;
        self.sync_hp_stat();
    }

    /// Autosave (C10): the separate autosave slot, written at
    /// chapter completions and Photo Spot rests.
    pub fn autosave(&mut self) {
        if self.save_store.save_autosave(&self.state).is_ok() {
            if let (Some(dir), Some(raw)) = (&self.save_dir, self.save_store.raw_autosave()) {
                let raw = raw.to_string();
                let _ = std::fs::create_dir_all(dir);
                let _ = std::fs::write(dir.join("autosave.txt"), raw);
            }
        }
    }

    /// Photo Spot rest (recovered save-point semantics): full
    /// HP restore, Heal-Crystal MP refill, autosave.
    pub fn rest_at_photo_spot(&mut self) {
        self.hp = self.max_hp();
        self.mp = self.max_mp();
        self.sync_hp_stat();
        self.autosave();
        cue_se(&mut self.cues, "SE_UI_Save");
    }

    /// The Witch shop (C8): buy one crystal upgrade for EXP.
    /// Heart Crystals also heal their +20 on the spot (the
    /// recovered ItemGet buff).
    pub fn buy_upgrade(&mut self, track: UpgradeTrack) -> bool {
        if !self.shop_open {
            return false;
        }
        let price = shop_price(track);
        if self.state.exp < price {
            return false;
        }
        if !self.state.record_upgrade(track) {
            return false;
        }
        self.state.exp -= price;
        if track == UpgradeTrack::Heart {
            self.hp = (self.hp + 20).min(self.max_hp());
        }
        if track == UpgradeTrack::Healing {
            self.mp = self.max_mp();
        }
        self.sync_hp_stat();
        cue_se(&mut self.cues, "SE_Get_EXP");
        true
    }

    /// The Witch's Amplify processing (C8): one Boost
    /// (Amplify) Crystal + EXP in, one Side-B soul mark out —
    /// the recovered second-aspect unlock.
    pub fn process_amplify(&mut self) -> bool {
        if !self.shop_open || self.state.exp < AMPLIFY_PROCESS_EXP {
            return false;
        }
        if !self.state.spend_upgrade(UpgradeTrack::Boost) {
            return false;
        }
        self.state.exp -= AMPLIFY_PROCESS_EXP;
        self.state.add_soul_marks(1, SOUL_MARK_TOTAL, true);
        self.sync_hp_stat();
        true
    }

    /// The extract target: the NEAREST in-range extractable.
    /// Play-discovered cure (2026-12-24): this returned the
    /// first in-range entry in vector order, and bosses are
    /// appended last, so a boss in range extracted only after
    /// every in-range charmed regular ahead of it in the
    /// vector (playthrough queues ran 6-23 deep).
    fn nearest_extractable(&self) -> Option<usize> {
        self.enemies
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                e.state != EnemyState::Active
                    && e.state != EnemyState::Extracted
                    && (e.x - self.player_x).abs() < 70.0
            })
            .min_by(|(_, a), (_, b)| {
                (a.x - self.player_x)
                    .abs()
                    .total_cmp(&(b.x - self.player_x).abs())
            })
            .map(|(i, _)| i)
    }

    /// RECOVERED player damage (C1): damage = round(enemy ATK
    /// × difficulty attack scale) (the buff terms are 1.0 at
    /// base), CP gains (damage / MaxHP) × CPBuff, then the
    /// reaction: 1.2 s invincibility, 0.48 s stun with 4.8
    /// knockback, or the knockdown path (4.0 s ground + 0.5 s
    /// get-up). At 0 HP the knock-out sequence runs — the
    /// original has no game-over screen; revive is the
    /// stage-entry full heal after the death tween (2.0 s, or
    /// the SalomeLose 4.8 s inside a boss fight).
    fn hurt_player(&mut self, atk: i64, knockdown: bool, from_x: f32) {
        if self.iframes > 0 || self.dead_ticks > 0 || self.extract_scene.is_some() {
            return;
        }
        let scale = self.settings.difficulty_attack_scale();
        let dmg = (atk.max(0) as f32 * scale).round() as u32;
        if dmg == 0 {
            return;
        }
        self.hp = self.hp.saturating_sub(dmg);
        self.cp = (self.cp + dmg as f32 / self.max_hp().max(1) as f32 * PLAYER_CP_BUFF).min(1.0);
        self.floaters.push(FloatText {
            x: self.player_x,
            y: self.player_y - 120.0,
            text: format!("-{dmg}"),
            ticks: 50,
        });
        self.iframes = ticks(PLAYER_INVINCIBLE_SECONDS);
        if self.hp == 0 {
            cue_se(&mut self.cues, "SE_MainCharacter_Dead");
            self.dead_ticks = if self.boss.is_some() {
                ticks(4.8) // SalomeLose gate
            } else {
                ticks(2.0) // death tween
            };
            return;
        }
        cue_se(&mut self.cues, "SE_MainCharacter_Damage");
        let dir = if self.player_x >= from_x { 1.0 } else { -1.0 };
        // RECOVERED knockback (C1 mining §1.3; play-discovered
        // cure 2026-12-24): the Damage FSM sets a sustained
        // velocity for the reaction — MoveDamage 4.8 u/s held
        // through the 0.48 s stun on a normal hit; on a
        // knockdown, x2.4 (attacker to a side) or x1.8 (zero
        // offset) with a 0.6 u/s lift, held 0.3 s before
        // Falling. The build's earlier impulse decayed
        // x0.8/tick (~12 px total displacement), which left
        // the player inside strike range and chain-locked her
        // against heavy bosses.
        if knockdown {
            let mult = if (self.player_x - from_x).abs() < 1.0 {
                PLAYER_KNOCKDOWN_MULT_ZERO
            } else {
                PLAYER_KNOCKDOWN_MULT_SIDE
            };
            self.kb_vx = dir * PLAYER_KNOCKBACK * mult * PX_PER_UNIT;
            self.kb_ticks = ticks(PLAYER_KNOCKDOWN_RISE_SECONDS);
            if self.on_ground {
                self.vy = -PLAYER_KNOCKDOWN_LIFT * PX_PER_UNIT;
                self.on_ground = false;
                self.standing_platform = None;
            }
            self.knockdown_ticks = ticks(PLAYER_KNOCKDOWN_SECONDS) + ticks(0.5);
        } else {
            self.kb_vx = dir * PLAYER_KNOCKBACK * PX_PER_UNIT;
            self.kb_ticks = ticks(PLAYER_HIT_STUN_SECONDS);
            self.stun_ticks = ticks(PLAYER_HIT_STUN_SECONDS);
        }
    }

    fn revive(&mut self) {
        // Stage re-entry (recovered IntoStage full heal) at
        // the chapter span's start. A live boss resets: its
        // beat re-arms.
        let (start, _) = CHAPTERS[self.chapter].span;
        self.player_x = start + 40.0;
        self.player_y = GROUND_Y;
        self.vy = 0.0;
        self.hp = self.max_hp();
        self.sync_hp_stat();
        if let Some(bi) = self.boss.take() {
            self.enemies.remove(bi);
            self.pending = Pending::None;
            self.beat_fired = false;
        }
        let area = self.area_index();
        self.last_area = area;
        if let Some(e) = audio::area_bgm(AREAS[area]) {
            self.cues.push(Cue::Bgm(Some(e.name)));
        }
    }

    fn start_extract_scene(&mut self, i: usize) {
        let class = self.enemies[i].class;
        self.extract_scene = Some(ExtractScene {
            enemy: i,
            ticks_left: EXTRACT_SCENE_TICKS,
            class,
        });
        self.cues.push(Cue::Snapshot("GameSex"));
        let pick = self.swing as u32;
        self.swing += 1;
        cue_se_pick(&mut self.cues, "SE_Sex_", pick);
        if let Some(e) = audio::family_pick("CV_CG_Sex_", pick as usize) {
            self.cues.push(Cue::Voice(e.name));
        }
    }

    fn finish_extract_scene(&mut self) {
        let Some(scene) = self.extract_scene.take() else {
            return;
        };
        let i = scene.enemy;
        if i < self.enemies.len() {
            self.enemies[i].state = EnemyState::Extracted;
        }
        let exp = if i < self.enemies.len() {
            self.enemies[i].exp
        } else {
            0
        };
        self.state.record_extract(scene.class);
        if exp > 0 {
            self.state.add_exp(exp as u32);
        }
        self.state.add_soul_marks(1, SOUL_MARK_TOTAL, false);
        self.extracts_this_stage += 1;
        self.sync_hp_stat();
        self.cues.push(Cue::Snapshot("Base"));
        cue_se(&mut self.cues, "SE_Get_EXP");
        // Boss flow: the defeat (CG) group opens.
        if self.boss == Some(i) {
            self.boss = None;
            if let Some(Beat::Boss { defeat_title, .. }) = self.current_beat() {
                if let Some(g) = group_for_title(defeat_title) {
                    self.dialogue_request = Some(g);
                    self.pending = Pending::BossDefeat;
                }
            }
            let area = self.area_index();
            if let Some(e) = audio::area_bgm(AREAS[area]) {
                self.cues.push(Cue::Bgm(Some(e.name)));
            }
        }
    }

    fn fire_beat(&mut self) {
        self.beat_fired = true;
        match self.current_beat() {
            Some(Beat::Dialogue(title)) => {
                if let Some(g) = group_for_title(title) {
                    self.dialogue_request = Some(g);
                    self.pending = Pending::Dialogue;
                }
            }
            Some(Beat::Boss { room_title, .. }) => {
                if let Some(g) = group_for_title(room_title) {
                    self.dialogue_request = Some(g);
                    self.pending = Pending::BossRoom;
                }
            }
            None => {}
        }
    }

    fn spawn_boss(&mut self) {
        let Some(Beat::Boss { class, bgm, .. }) = self.current_beat() else {
            return;
        };
        let mut row = class_row(class);
        // ESTATE boss scaling: the original's boss STATS rows
        // are not attributable to bosses from the FSM layer
        // (mining §6.2's join limit); the build scales the
        // class row's HP ×4 and keeps its ATK.
        row.max_hp *= 4;
        let tx = self.beat_trigger_x().unwrap_or(self.player_x);
        let x = (tx + 320.0).min(CHAPTERS[self.chapter].span.1 - 60.0);
        let mut boss = Enemy::spawn(class, x, row);
        boss.is_boss = true;
        self.enemies.push(boss);
        self.boss = Some(self.enemies.len() - 1);
        self.pending = Pending::BossFight;
        if let Some(e) = audio::audio_entry(bgm) {
            self.cues.push(Cue::Bgm(Some(e.name)));
        }
    }

    fn complete_beat(&mut self) {
        self.pending = Pending::None;
        self.beat_fired = false;
        self.beat_index += 1;
        if self.beat_index < CHAPTERS[self.chapter].beats.len() {
            return;
        }
        // Chapter complete.
        match self.chapter {
            0 => self.state.complete_prologue(),
            c => self.state.complete_chapter(c as u32),
        }
        self.sync_hp_stat();
        if self.chapter + 1 >= CHAPTERS.len() {
            self.autosave();
            self.screen = Screen::Done;
            return;
        }
        self.chapter += 1;
        self.beat_index = 0;
        let (start, _) = CHAPTERS[self.chapter].span;
        self.player_x = start + 40.0;
        self.player_y = GROUND_Y;
        self.vy = 0.0;
        self.hp = self.max_hp();
        self.mp = self.max_mp();
        self.sync_hp_stat();
        self.autosave();
        let area = self.area_index();
        self.last_area = area;
        if let Some(e) = audio::area_bgm(AREAS[area]) {
            self.cues.push(Cue::Bgm(Some(e.name)));
        }
    }

    pub fn step(&mut self, input: Input) {
        if self.attack_cooldown > 0 {
            self.attack_cooldown -= 1;
        }
        match self.screen {
            Screen::Title | Screen::Done => return,
            Screen::Dialogue => return, // dialogue advances via advance_dialogue()
            Screen::Stage => {}
        }
        if self.shop_open {
            return;
        }
        // Extract scene (C6): combat frozen while it plays.
        if let Some(scene) = &mut self.extract_scene {
            scene.ticks_left = scene.ticks_left.saturating_sub(1);
            if scene.ticks_left == 0 {
                self.finish_extract_scene();
            }
            return;
        }
        // Knock-out sequence (C1): input and enemies frozen.
        if self.dead_ticks > 0 {
            self.dead_ticks -= 1;
            if self.dead_ticks == 0 {
                self.revive();
            }
            return;
        }
        // Per-tick timers.
        if self.iframes > 0 {
            self.iframes -= 1;
        }
        if self.courage_ticks > 0 {
            self.courage_ticks -= 1;
        }
        if self.heartbeat_cd > 0 {
            self.heartbeat_cd -= 1;
        }
        if self.drop_timer > 0 {
            self.drop_timer -= 1;
        }
        self.floaters.retain_mut(|f| {
            f.ticks = f.ticks.saturating_sub(1);
            f.ticks > 0
        });
        // SP regen: +1 per recovered Time_ReSP tick.
        self.sp_acc += DT;
        while self.sp_acc >= torogao_succubus_core::values::PLAYER_SP_TICK_SECONDS {
            self.sp_acc -= torogao_succubus_core::values::PLAYER_SP_TICK_SECONDS;
            self.sp = (self.sp + 1).min(PLAYER_MAX_SP);
        }
        let stunned = self.stun_ticks > 0 || self.knockdown_ticks > 0;
        if self.stun_ticks > 0 {
            self.stun_ticks -= 1;
        }
        if self.knockdown_ticks > 0 {
            self.knockdown_ticks -= 1;
        }
        // Movement.
        let prev_x = self.player_x;
        if stunned {
            // Sustained knockback (recovered): kb_vx is held
            // for kb_ticks, then the reaction is stationary.
            if self.kb_ticks > 0 {
                self.kb_ticks -= 1;
                self.vx = self.kb_vx;
            } else {
                self.vx = 0.0;
            }
        } else if input.down && self.on_ground {
            self.vx = 0.0; // crouch (recovered tip behaviour)
        } else {
            let mut speed = PLAYER_WALK_SPEED;
            if self.courage_ticks > 0 {
                speed *= 1.3; // Necklace of Courage potential-awakening speed
            }
            if self.dash_ticks > 0 {
                self.dash_ticks -= 1;
                speed = PLAYER_DASH_SPEED;
                self.vx = self.facing * speed * PX_PER_UNIT;
            } else if input.dash && self.sp >= PLAYER_DASH_SP {
                self.sp -= PLAYER_DASH_SP;
                self.dash_ticks = ticks(PLAYER_DASH_TIME);
                self.dash_serial += 1;
                // Dash invincibility: the recovered duration
                // is unpinnable (mining §7), so the build
                // grants it for the dash's own duration — an
                // estate simplification, named.
                self.iframes = self.iframes.max(self.dash_ticks);
                speed = PLAYER_DASH_SPEED;
                self.vx = self.facing * speed * PX_PER_UNIT;
                cue_se(&mut self.cues, "SE_MainCharacter_Dash");
            } else if input.left {
                self.vx = -speed * PX_PER_UNIT;
                self.facing = -1.0;
            } else if input.right {
                self.vx = speed * PX_PER_UNIT;
                self.facing = 1.0;
            } else {
                self.vx = 0.0;
            }
        }
        let mut new_x = (self.player_x + self.vx * DT).clamp(10.0, Self::world_width() - 10.0);
        // Rainbow Gates (C8): solid until the Rainbow Gem is
        // set into them.
        if !self.state.has_item("RainbowGem") {
            for g in &self.gates {
                if prev_x <= g.x && new_x > g.x {
                    new_x = g.x - 6.0;
                } else if prev_x >= g.x && new_x < g.x {
                    new_x = g.x + 6.0;
                }
            }
        }
        // Burnable obstacles (C8): solid while unburned.
        for b in &self.burnables {
            if b.hp > 0 && prev_x <= b.x && new_x > b.x {
                new_x = b.x - 6.0;
            } else if b.hp > 0 && prev_x >= b.x && new_x < b.x {
                new_x = b.x + 6.0;
            }
        }
        self.player_x = new_x;
        // Area change re-points the looping BGM and records
        // the visit (map-explore tracking, C4).
        let area = self.area_index();
        if area != self.last_area {
            self.last_area = area;
            self.state.visit_area(AREAS[area], &AREAS);
            if let Some(e) = audio::area_bgm(AREAS[area]) {
                self.cues.push(Cue::Bgm(Some(e.name)));
            }
        }
        // Jump: recovered JumpForce; the Wind Spirit Amulet
        // grants the midair second jump (recovered item text);
        // variable height by release (recovered tip); S+jump
        // on a platform drops through (recovered tip).
        let jump_pressed = input.jump && !self.prev_jump;
        self.prev_jump = input.jump;
        if input.down && jump_pressed && self.standing_platform.is_some() {
            self.drop_timer = 12;
            self.on_ground = false;
            self.standing_platform = None;
        } else if jump_pressed && !stunned {
            let max_jumps = if self.state.has_item("WindSpiritAmulet") {
                2
            } else {
                1
            };
            if self.on_ground || self.jumps_used < max_jumps {
                self.vy = -PLAYER_JUMP_FORCE * PX_PER_UNIT;
                self.on_ground = false;
                self.standing_platform = None;
                self.jumps_used += 1;
                self.jump_cut = false;
                cue_se(&mut self.cues, "SE_MainCharacter_Jump");
            }
        }
        if !input.jump && !self.on_ground && !self.jump_cut && self.vy < -700.0 {
            self.vy = -700.0;
            self.jump_cut = true;
        }
        if !self.on_ground {
            // ESTATE gravity (no gravity constant exists in
            // the recovered layer): tuned so the recovered
            // JumpForce arcs ~400 px.
            const ESTATE_STAGE_GRAVITY_PX: f32 = 5500.0;
            self.vy += ESTATE_STAGE_GRAVITY_PX * DT;
            self.player_y += self.vy * DT;
            if self.vy > 0.0 && self.drop_timer == 0 {
                // One-way platform tops (C3 world data).
                for (i, p) in self.platforms.iter().enumerate() {
                    if self.player_x >= p.x
                        && self.player_x <= p.x + p.w
                        && self.player_y >= p.y
                        && self.player_y - self.vy * DT <= p.y + 1.0
                    {
                        self.player_y = p.y;
                        self.vy = 0.0;
                        self.on_ground = true;
                        self.standing_platform = Some(i);
                        self.jumps_used = 0;
                        break;
                    }
                }
            }
            if self.player_y >= GROUND_Y {
                self.player_y = GROUND_Y;
                self.vy = 0.0;
                self.on_ground = true;
                self.standing_platform = None;
                self.jumps_used = 0;
            }
        } else if let Some(i) = self.standing_platform {
            // Walking off a platform edge drops the player.
            let p = self.platforms[i];
            if self.player_x < p.x || self.player_x > p.x + p.w {
                self.on_ground = false;
                self.standing_platform = None;
            }
        }
        // Low-HP danger heartbeat (recovered Danger state).
        if self.hp > 0 && self.hp <= self.max_hp() / 5 && self.heartbeat_cd == 0 {
            cue_se(&mut self.cues, "SE_MainCharacter_Heartbeat");
            self.heartbeat_cd = 60;
        }
        // Pod cure (C9): 1 MP, heals MaxHP × Cure% / 100.
        if input.heal && !stunned && self.mp >= 1 && self.hp > 0 && self.hp < self.max_hp() {
            self.mp -= 1;
            let amount = self.max_hp() * PLAYER_CURE_PERCENT / 100;
            self.hp = (self.hp + amount).min(self.max_hp());
            cue_se(&mut self.cues, "SE_AttackPod_Heal_Into");
            cue_se(&mut self.cues, "SE_AttackPod_Heal_Hit");
            self.floaters.push(FloatText {
                x: self.player_x,
                y: self.player_y - 120.0,
                text: format!("+{amount}"),
                ticks: 50,
            });
        }
        // OverSkill (C9): CP ≥ 1.0, family follows the current
        // weapon (mining §4.5: weapon 0 Cannon / 1 BigFan /
        // 2 ClayMore).
        if input.skill && !stunned && self.cp >= 1.0 {
            self.cp = 0.0;
            let atk = self.state.player_stats_atk();
            match self.weapon {
                Weapon::Shot => {
                    cue_se(&mut self.cues, "SE_MainSkill_Cannon");
                    cue_se(&mut self.cues, "SE_MainSkill_Cannon_Into");
                    self.projectiles.push((
                        self.player_x + self.facing * 24.0,
                        self.player_y - 40.0,
                        self.facing * 30.0,
                        Weapon::Shot,
                        OVERSKILL_CANNON_MULT,
                    ));
                }
                Weapon::Fan => {
                    cue_se(&mut self.cues, "SE_MainWeapon_FanFire");
                    for dy in [-28.0, -14.0, 0.0, 14.0, 28.0] {
                        self.projectiles.push((
                            self.player_x + self.facing * 20.0,
                            self.player_y - 40.0 + dy,
                            self.facing * 21.0,
                            Weapon::Fan,
                            OVERSKILL_BIGFAN_MULT,
                        ));
                    }
                }
                Weapon::Sword => {
                    cue_se(&mut self.cues, "SE_MainSkill_Claymore");
                    let px = self.player_x;
                    let dmg = atk * OVERSKILL_CLAYMORE_MULT;
                    let cg = self.charm_gain();
                    let mut outcomes = Vec::new();
                    for e in self.enemies.iter_mut() {
                        if e.state == EnemyState::Active
                            && (e.x - px) * self.facing > 0.0
                            && (e.x - px).abs() < 140.0
                        {
                            outcomes.push((e.x, hit_enemy(e, dmg, cg)));
                        }
                    }
                    for (x, outcome) in outcomes {
                        self.push_floater(x, format!("{dmg}"));
                        self.cue_hit(Weapon::Sword, outcome);
                    }
                    cue_se(&mut self.cues, "SE_MainSkill_Claymore_Hit");
                }
            }
            if self.state.has_item("NecklaceOfCourage") {
                self.courage_ticks = ticks(5.0);
            }
        }
        // Attack. Fire cues are the weapons' own SE families
        // in the bank; the swing counter rotates the pick
        // deterministically inside each family.
        if input.attack && self.attack_cooldown == 0 && !stunned {
            self.attack_cooldown = self.weapon.interval_ticks();
            let swing = self.swing as u32;
            self.swing += 1;
            let atk = self.state.player_stats_atk();
            match self.weapon {
                Weapon::Shot => {
                    cue_se_pick(&mut self.cues, "SE_MainWeapon_BulletShot_", swing);
                    self.projectiles.push((
                        self.player_x + self.facing * 20.0,
                        self.player_y - 40.0,
                        self.facing * WEAPON_BULLET_SPEED * PX_PER_UNIT * DT,
                        Weapon::Shot,
                        0,
                    ));
                }
                Weapon::Fan => {
                    cue_se(&mut self.cues, "SE_MainWeapon_FanFire");
                    for dy in [-14.0, 0.0, 14.0] {
                        self.projectiles.push((
                            self.player_x + self.facing * 20.0,
                            self.player_y - 40.0 + dy,
                            self.facing * 21.0,
                            Weapon::Fan,
                            0,
                        ));
                    }
                }
                Weapon::Sword => {
                    cue_se_pick(&mut self.cues, "SE_MainWeapon_SwordSlash_", swing);
                    let px = self.player_x;
                    let dmg = atk * Weapon::Sword.mult();
                    let cg = self.charm_gain();
                    let mut outcomes = Vec::new();
                    for e in self.enemies.iter_mut() {
                        if e.state == EnemyState::Active
                            && (e.x - px) * self.facing > 0.0
                            && (e.x - px).abs() < 80.0
                        {
                            outcomes.push((e.x, hit_enemy(e, dmg, cg)));
                        }
                    }
                    for (x, outcome) in outcomes {
                        self.push_floater(x, format!("{dmg}"));
                        self.cue_hit(Weapon::Sword, outcome);
                    }
                }
            }
        }
        // Projectiles.
        let mut projs = std::mem::take(&mut self.projectiles);
        for p in projs.iter_mut() {
            p.0 += p.2;
        }
        projs.retain(|p| p.0 > 0.0 && p.0 < Self::world_width());
        let atk = self.state.player_stats_atk();
        let cg = self.charm_gain();
        let mut proj_outcomes = Vec::new();
        for p in &projs {
            // Fan fireballs burn burnable obstacles (C8).
            if p.3 == Weapon::Fan {
                for b in self.burnables.iter_mut() {
                    if b.hp > 0 && (b.x - p.0).abs() < 22.0 {
                        b.hp -= (atk * Weapon::Fan.mult()) as i64;
                    }
                }
            }
            for e in self.enemies.iter_mut() {
                if e.state == EnemyState::Active && (e.x - p.0).abs() < 22.0 {
                    let mult = if p.4 > 0 { p.4 } else { p.3.mult() };
                    let dmg = atk * mult;
                    proj_outcomes.push((p.3, e.x, dmg, hit_enemy(e, dmg, cg)));
                }
            }
        }
        for (weapon, x, dmg, outcome) in proj_outcomes {
            self.push_floater(x, format!("{dmg}"));
            self.cue_hit(weapon, outcome);
        }
        self.projectiles = projs;
        // Dash impact (C8, Hard Leather Boots): contact during
        // a dash deals the recovered impact damage
        // StatsATK × ImpactMultiply, once per enemy per dash.
        if self.dash_ticks > 0 {
            let px = self.player_x;
            let serial = self.dash_serial;
            let dmg = atk * PLAYER_IMPACT_MULTIPLY;
            let cg = self.charm_gain();
            let mut outcomes = Vec::new();
            for e in self.enemies.iter_mut() {
                if e.state == EnemyState::Active
                    && e.impacted_dash != serial
                    && (e.x - px).abs() < 38.0
                {
                    e.impacted_dash = serial;
                    e.x += self.facing * 40.0;
                    outcomes.push((e.x, hit_enemy(e, dmg, cg)));
                }
            }
            if !outcomes.is_empty() {
                cue_se_pick(
                    &mut self.cues,
                    "SE_MainCharacter_Impact_",
                    self.swing as u32,
                );
                for (x, outcome) in outcomes {
                    self.push_floater(x, format!("{dmg}"));
                    self.cue_hit(Weapon::Sword, outcome);
                }
            }
        }
        // Enemies (C2): patrol / chase / wind-up / strike over
        // the recovered per-row tuning.
        let px = self.player_x;
        let py = self.player_y;
        let difficulty = self.settings.difficulty;
        let mut strikes: Vec<(i64, bool, f32)> = Vec::new();
        for e in self.enemies.iter_mut() {
            if e.state != EnemyState::Active {
                continue;
            }
            if e.contact_cd > 0 {
                e.contact_cd -= 1;
            }
            let dx = px - e.x;
            let adx = dx.abs();
            match &mut e.mode {
                EnemyMode::Patrol => {
                    e.x += e.dir * e.speed * 30.0 * DT;
                    if (e.x - e.home_x).abs() > 90.0 {
                        e.dir = -e.dir;
                    }
                    if adx < 280.0 {
                        e.mode = EnemyMode::Chase;
                    }
                }
                EnemyMode::Chase => {
                    let chase = if e.atk_move_speed > 0.0 {
                        e.atk_move_speed
                    } else {
                        e.speed
                    };
                    e.dir = if dx > 0.0 { 1.0 } else { -1.0 };
                    e.x += e.dir * chase * 30.0 * DT;
                    if adx < 54.0 {
                        e.mode = EnemyMode::Windup(if difficulty == 2 { 12 } else { 18 });
                    } else if adx > 340.0 {
                        e.mode = EnemyMode::Patrol;
                    }
                }
                EnemyMode::Windup(t) => {
                    *t = t.saturating_sub(1);
                    if *t == 0 {
                        if adx < 70.0 && (py - GROUND_Y).abs() < 90.0 {
                            let heavy = e.is_boss
                                || matches!(
                                    e.class,
                                    EnemyClass::Orc | EnemyClass::Demon | EnemyClass::Elite
                                );
                            strikes.push((e.atk, heavy, e.x));
                        }
                        e.mode = EnemyMode::Recover(36);
                    }
                }
                EnemyMode::Recover(t) => {
                    *t = t.saturating_sub(1);
                    if *t == 0 {
                        e.mode = EnemyMode::Chase;
                    }
                }
            }
            // Contact damage on the recovered 1.2 s cadence.
            if adx < 30.0 && e.contact_cd == 0 && (py - GROUND_Y).abs() < 90.0 {
                strikes.push((e.atk, false, e.x));
                e.contact_cd = ticks(PLAYER_INVINCIBLE_SECONDS);
            }
        }
        for (atk_v, heavy, from_x) in strikes {
            self.hurt_player(atk_v, heavy, from_x);
        }
        // Enemy separation (play-discovered cure 2026-12-24):
        // keep Active enemies from occupying the same x.
        separate_enemies(&mut self.enemies);
        // Interact: extract > Photo Spot > Witch > side point.
        if input.extract && !stunned {
            if let Some(i) = self.nearest_extractable() {
                self.start_extract_scene(i);
            } else if (self.player_x - world_data::photo_spot_x(self.area_index())).abs() < 60.0 {
                self.rest_at_photo_spot();
            } else if (self.player_x - world_data::witch_x()).abs() < 60.0 {
                self.shop_open = true;
                cue_se(&mut self.cues, "SE_AttackPod_Bring");
            } else {
                for (idx, sp) in self.side_points.iter().enumerate() {
                    if sp.next < sp.titles.len() && (self.player_x - sp.x).abs() < 60.0 {
                        if let Some(g) = group_for_title(sp.titles[sp.next]) {
                            self.dialogue_request = Some(g);
                            self.side_dialogue = Some(idx);
                        }
                        break;
                    }
                }
            }
        }
        // Item pickups on proximity (C8).
        let px = self.player_x;
        let mut collected: Vec<&'static str> = Vec::new();
        for p in self.pickups.iter_mut() {
            if !p.taken && (p.x - px).abs() < 30.0 {
                p.taken = true;
                collected.push(p.item);
            }
        }
        for item in collected {
            match item {
                "HeartCrystal" => {
                    self.state.record_upgrade(UpgradeTrack::Heart);
                    self.state.collect_item(item);
                    self.hp = (self.hp + 20).min(self.max_hp());
                }
                "PowerCrystal" => {
                    self.state.record_upgrade(UpgradeTrack::Power);
                    self.state.collect_item(item);
                }
                "HealCrystal" => {
                    self.state.record_upgrade(UpgradeTrack::Healing);
                    self.state.collect_item(item);
                    self.mp = self.max_mp();
                }
                "AmplifyCrystal" => {
                    self.state.record_upgrade(UpgradeTrack::Boost);
                    self.state.collect_item(item);
                }
                _ => {
                    self.state.collect_item(item);
                }
            }
            self.sync_hp_stat();
            cue_se(&mut self.cues, "SE_Get_EXP");
        }
        // Campaign beat trigger (C4): crossing the beat's x
        // fires it (dialogue request or boss room).
        if self.pending == Pending::None && !self.beat_fired {
            if let Some(tx) = self.beat_trigger_x() {
                let crossed =
                    (prev_x - tx) * (self.player_x - tx) <= 0.0 && prev_x != self.player_x;
                if crossed || (self.player_x - tx).abs() < 24.0 {
                    self.fire_beat();
                }
            }
        }
    }

    pub fn advance_dialogue(&mut self) -> bool {
        let (done, voice, group) = match &mut self.dialogue {
            Some(d) => {
                let done = d.advance();
                (done, d.pending_voice.take(), d.group_index)
            }
            None => return true,
        };
        if let Some(name) = voice {
            self.cues.push(Cue::Voice(name));
        }
        if done {
            // CG presentation completion unlocks the gallery
            // entry (C5).
            let cg = torogao_succubus_core::values::DIALOG_WIRING[group].cg_type;
            if cg != 0 {
                self.state.unlock_gallery(cg);
            }
            if let Some(sp) = self.side_dialogue.take() {
                if sp < self.side_points.len() {
                    self.side_points[sp].next += 1;
                }
            } else {
                match self.pending {
                    Pending::Dialogue => self.complete_beat(),
                    Pending::BossRoom => self.spawn_boss(),
                    Pending::BossDefeat => self.complete_beat(),
                    _ => {}
                }
            }
            self.dialogue = None;
            // complete_beat may have ended the campaign
            // (Screen::Done on the final chapter); only a
            // dialogue that left the screen in Dialogue state
            // returns to the stage.
            if self.screen == Screen::Dialogue {
                self.screen = Screen::Stage;
            }
        }
        done
    }

    /// Sound a landed hit: the weapon family's hit cue, plus
    /// the charm cue on the exact tick an enemy crosses into
    /// Charmed. A Downed transition carries no generic cue —
    /// the bank's down/death sounds are per-character names
    /// this layer does not guess at.
    fn cue_hit(&mut self, weapon: Weapon, outcome: HitOutcome) {
        let swing = self.swing as u32;
        match weapon {
            Weapon::Shot => cue_se_pick(&mut self.cues, "SE_MainWeapon_BulletHit_", swing),
            Weapon::Sword => cue_se_pick(&mut self.cues, "SE_MainWeapon_SwordHit_", swing),
            Weapon::Fan => cue_se(&mut self.cues, "SE_MainWeapon_FanFire_Hit"),
        }
        if outcome == HitOutcome::Charmed {
            cue_se(&mut self.cues, "SE_IntoCharm");
        }
    }

    /// Charm gained per landed hit: the recovered FuckMultiply
    /// chain (StatsATK × 25 / base ATK — 25 per hit at the
    /// base ATK of 2, scaling with ATK growth).
    fn charm_gain(&self) -> u32 {
        self.state.player_stats_atk() * PLAYER_FUCK_MULTIPLY / PLAYER_BASE_ATK.max(1)
    }

    fn push_floater(&mut self, x: f32, text: String) {
        self.floaters.push(FloatText {
            x,
            y: GROUND_Y - 120.0,
            text,
            ticks: 40,
        });
    }
}

/// Minimum centre spacing between two Active enemies, px.
/// ESTATE (physics analogue, named): the original's enemies
/// are Unity physics bodies and cannot overlap; the build has
/// no physics step, so Active enemies are separated after
/// movement. Play-discovered cure (2026-12-24): without
/// separation a chase stack converges on a single x and every
/// member's contact strike lands inside the same window
/// (playthrough journal: several hundred damage in one
/// brokered command window). No spacing constant exists in
/// the recovered layer; 48 px sits between the recovered
/// contact range (30) and strike range (70). A boss is not
/// pushed by a regular enemy — the regular takes the full
/// push.
pub const ENEMY_SEPARATION: f32 = 48.0;

fn separate_enemies(enemies: &mut [Enemy]) {
    for i in 0..enemies.len() {
        for j in (i + 1)..enemies.len() {
            if enemies[i].state != EnemyState::Active || enemies[j].state != EnemyState::Active {
                continue;
            }
            let dx = enemies[j].x - enemies[i].x;
            if dx.abs() >= ENEMY_SEPARATION {
                continue;
            }
            let push = ENEMY_SEPARATION - dx.abs();
            let (push_i, push_j) = match (enemies[i].is_boss, enemies[j].is_boss) {
                (true, false) => (0.0, push),
                (false, true) => (push, 0.0),
                _ => (push / 2.0, push / 2.0),
            };
            let sign = if dx >= 0.0 { 1.0 } else { -1.0 };
            enemies[i].x -= sign * push_i;
            enemies[j].x += sign * push_j;
        }
    }
}

/// One landed hit on an enemy (shared by melee, projectiles,
/// dash impact and OverSkills): HP down, charm up,
/// transitions at 0 HP / full charm.
fn hit_enemy(e: &mut Enemy, dmg: u32, charm_gain: u32) -> HitOutcome {
    e.hp -= dmg as i64;
    e.charm = (e.charm + charm_gain).min(100);
    if e.hp <= 0 {
        e.state = EnemyState::Downed;
        HitOutcome::Downed
    } else if e.charm >= 100 {
        e.state = EnemyState::Charmed;
        HitOutcome::Charmed
    } else {
        HitOutcome::Hit
    }
}

/// What one landed hit did to the enemy.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum HitOutcome {
    Hit,
    Downed,
    Charmed,
}

impl Default for Game {
    fn default() -> Self {
        Game::new()
    }
}
