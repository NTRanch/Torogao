//! Headless game simulation for the Succubus Successor playable
//! build (Leg C). All rendering lives in `play_main.rs`; this
//! module is the deterministic, testable game: title → stage
//! traversal → combat → charm/extract → dialogue → save/load.
//!
//! Value provenance, stated once and true everywhere below:
//! - Enemy HP/ATK/speed tuning comes from the recovered STATS
//!   rows (`torogao_succubus_core::values::stats_rows`), except
//!   rows whose ATK is the recovered 9999 sentinel, which are
//!   excluded from playable spawns (named here, not hidden).
//! - Extract thresholds, milestones, achievements, skins,
//!   dialogue wiring, and the R18 buckets are the recovered /
//!   measured values in the core crate.
//! - Player damage, charm-per-hit, movement feel, and the stage
//!   layout are ESTATE design values (`ESTATE_*` in the core,
//!   `ESTATE_LAYOUT` here): the recovery did not reach them
//!   (residual R1 tail) and they are named as the estate's own.

use torogao_succubus_core::audio;
use torogao_succubus_core::values::{
    ESTATE_CHARM_PER_HIT, ESTATE_FAN_DAMAGE, ESTATE_GRAVITY, ESTATE_PLAYER_DASH_MULT,
    ESTATE_PLAYER_JUMP_VELOCITY, ESTATE_PLAYER_MAX_HP, ESTATE_PLAYER_WALK_SPEED,
    ESTATE_SHOT_DAMAGE, ESTATE_SWORD_DAMAGE, StatsRow, common_stats_row, stats_rows,
};
use torogao_succubus_core::{CoreError, EnemyClass, GameState, SaveStore, VoiceChannel};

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
    /// ESTATE damage per hit for this family (core `ESTATE_*`).
    pub fn damage(self) -> u32 {
        match self {
            Weapon::Shot => ESTATE_SHOT_DAMAGE,
            Weapon::Sword => ESTATE_SWORD_DAMAGE,
            Weapon::Fan => ESTATE_FAN_DAMAGE,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Weapon::Shot => "Shot",
            Weapon::Sword => "Sword",
            Weapon::Fan => "Fan",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EnemyState {
    Active,
    /// Charm reached 100: extractable.
    Charmed,
    /// HP reached 0: downed, extractable (defeat extract).
    Downed,
    Extracted,
}

#[derive(Clone, Debug)]
pub struct Enemy {
    pub class: EnemyClass,
    pub x: f32,
    pub hp: i64,
    pub atk: i64,
    pub speed: f32,
    pub charm: u32,
    pub state: EnemyState,
    pub home_x: f32,
    pub dir: f32,
}

impl Enemy {
    fn spawn(class: EnemyClass, x: f32, row: StatsRow) -> Enemy {
        Enemy {
            class,
            x,
            hp: row.max_hp.max(1),
            atk: row.atk.max(0),
            speed: row.walk_speed.abs().max(0.4),
            charm: 0,
            state: EnemyState::Active,
            home_x: x,
            dir: -1.0,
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

/// ESTATE_LAYOUT spawn plan: (area index, class, x offset).
/// Castle carries the 12 Elites the measured ELITE threshold
/// (12) is proven against in the scripted playthrough.
pub fn spawn_plan() -> Vec<(usize, EnemyClass, f32)> {
    let mut plan = Vec::new();
    for i in 0..12 {
        plan.push((0, EnemyClass::Elite, 500.0 + i as f32 * 85.0));
    }
    plan.push((0, EnemyClass::Soldier, 300.0));
    plan.push((1, EnemyClass::Rookie, 400.0));
    plan.push((1, EnemyClass::Orc, 900.0));
    plan.push((2, EnemyClass::Elf, 500.0));
    plan.push((2, EnemyClass::Demon, 1100.0));
    plan.push((3, EnemyClass::Soldier, 600.0));
    plan.push((4, EnemyClass::Orc, 700.0));
    plan.push((5, EnemyClass::Rookie, 500.0));
    plan.push((6, EnemyClass::Demon, 800.0));
    plan
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Input {
    pub left: bool,
    pub right: bool,
    pub jump: bool,
    pub dash: bool,
    pub attack: bool,
    pub extract: bool,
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
/// the group whose lines are the `Prologue_*` events — the
/// group the R1 scripted playthrough and the R3 autoplay play,
/// and the group the Act 2 extract-threshold trigger opens.
pub const PROLOGUE_DIALOGUE_GROUP: usize = 1;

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
    pub weapon: Weapon,
    pub skin_id: u32,
    pub enemies: Vec<Enemy>,
    pub projectiles: Vec<(f32, f32, f32, Weapon)>, // x, y, vx, family
    pub dialogue: Option<Dialogue>,
    /// A dialogue the sim asks the front-end to open (Act 2,
    /// 2026-12-24): set by the extract-threshold trigger,
    /// serviced by the front-end (or autoplay) calling
    /// `open_dialogue`. The sim cannot open dialogue itself —
    /// the seat's line texts live outside it. Before this act
    /// nothing set an equivalent request, so dialogue could
    /// never open in interactive play.
    pub dialogue_request: Option<usize>,
    prologue_dialogue_requested: bool,
    prologue_dialogue_done: bool,
    /// Sounded-cue outbox (R3): the sim appends, the front-end
    /// drains and sounds. Never read by the sim itself, so the
    /// deterministic transcripts are untouched by it.
    pub cues: Vec<Cue>,
    last_area: usize,
    swing: u32,
    pub save_store: SaveStore,
    pub save_dir: Option<std::path::PathBuf>,
    pub last_save_error: Option<CoreError>,
    pub extracts_this_stage: u32,
    attack_cooldown: u32,
    dash_cooldown: u32,
}

impl Game {
    pub fn new() -> Game {
        let enemies = spawn_plan()
            .into_iter()
            .map(|(area, class, off)| {
                Enemy::spawn(class, area as f32 * AREA_W + off, class_row(class))
            })
            .collect();
        let mut st = GameState::new();
        st.set_hp(ESTATE_PLAYER_MAX_HP);
        Game {
            screen: Screen::Title,
            state: st,
            player_x: 80.0,
            player_y: GROUND_Y,
            vx: 0.0,
            vy: 0.0,
            facing: 1.0,
            on_ground: true,
            hp: ESTATE_PLAYER_MAX_HP,
            weapon: Weapon::Shot,
            skin_id: 1, // the one default-unlocked recovered skin row
            enemies,
            projectiles: Vec::new(),
            dialogue: None,
            dialogue_request: None,
            prologue_dialogue_requested: false,
            prologue_dialogue_done: false,
            cues: Vec::new(),
            last_area: 0,
            swing: 0,
            save_store: SaveStore::new("estate-analogue-key"),
            save_dir: None,
            last_save_error: None,
            extracts_this_stage: 0,
            attack_cooldown: 0,
            dash_cooldown: 0,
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

    /// Title → stage. Starting a run is the estate analogue of
    /// the original's initial load pass: it marks the save
    /// store loaded, after which saves are accepted. Before
    /// this call, `save` is refused (SaveBeforeLoad), as
    /// measured in the original.
    pub fn start_run(&mut self) {
        self.save_store.mark_loaded();
        self.state.prologue_started = true;
        self.screen = Screen::Stage;
        // Run start sounds: the area's BGM track and the
        // title-start UI cue, both exact names in the banks.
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
                    let _ = std::fs::write(dir.join(format!("save_slot_{slot}.txt")), raw);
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
                self.state = st;
                return Ok(());
            }
        }
        let st = self.save_store.load(slot)?;
        self.state = st;
        Ok(())
    }

    fn nearest_extractable(&self) -> Option<usize> {
        self.enemies.iter().position(|e| {
            e.state != EnemyState::Active
                && e.state != EnemyState::Extracted
                && (e.x - self.player_x).abs() < 70.0
        })
    }

    pub fn step(&mut self, input: Input) {
        if self.attack_cooldown > 0 {
            self.attack_cooldown -= 1;
        }
        if self.dash_cooldown > 0 {
            self.dash_cooldown -= 1;
        }
        match self.screen {
            Screen::Title | Screen::Done => return,
            Screen::Dialogue => return, // dialogue advances via advance_dialogue()
            Screen::Stage => {}
        }
        // Movement. Core ESTATE_* speeds are world units per
        // second; the stage renders 1 unit = 100 px, so pixel
        // velocity is speed * PX_PER_UNIT and the fixed-step
        // displacement is v * DT.
        const PX_PER_UNIT: f32 = 100.0;
        let mut speed = ESTATE_PLAYER_WALK_SPEED;
        if input.dash && self.dash_cooldown == 0 {
            speed *= ESTATE_PLAYER_DASH_MULT;
            self.dash_cooldown = 30;
            cue_se(&mut self.cues, "SE_MainCharacter_Dash");
        }
        if input.left {
            self.vx = -speed * PX_PER_UNIT;
            self.facing = -1.0;
        } else if input.right {
            self.vx = speed * PX_PER_UNIT;
            self.facing = 1.0;
        } else {
            self.vx = 0.0;
        }
        self.player_x = (self.player_x + self.vx * DT).clamp(10.0, Self::world_width() - 10.0);
        // Area change re-points the looping BGM at the new
        // area's named track.
        let area = self.area_index();
        if area != self.last_area {
            self.last_area = area;
            if let Some(e) = audio::area_bgm(AREAS[area]) {
                self.cues.push(Cue::Bgm(Some(e.name)));
            }
        }
        if input.jump && self.on_ground {
            self.vy = -ESTATE_PLAYER_JUMP_VELOCITY * PX_PER_UNIT;
            self.on_ground = false;
            cue_se(&mut self.cues, "SE_MainCharacter_Jump");
        }
        if !self.on_ground {
            self.vy += -ESTATE_GRAVITY * PX_PER_UNIT * DT;
            self.player_y += self.vy * DT;
            if self.player_y >= GROUND_Y {
                self.player_y = GROUND_Y;
                self.vy = 0.0;
                self.on_ground = true;
            }
        }
        // Attack. Fire cues are the weapons' own SE families
        // in the bank; the swing counter rotates the pick
        // deterministically inside each family.
        if input.attack && self.attack_cooldown == 0 {
            self.attack_cooldown = 12;
            let swing = self.swing;
            self.swing += 1;
            match self.weapon {
                Weapon::Shot => {
                    cue_se_pick(&mut self.cues, "SE_MainWeapon_BulletShot_", swing);
                    self.projectiles.push((
                        self.player_x + self.facing * 20.0,
                        self.player_y - 40.0,
                        self.facing * 9.0,
                        Weapon::Shot,
                    ));
                }
                Weapon::Fan => {
                    cue_se(&mut self.cues, "SE_MainWeapon_FanFire");
                    for dy in [-14.0, 0.0, 14.0] {
                        self.projectiles.push((
                            self.player_x + self.facing * 20.0,
                            self.player_y - 40.0 + dy,
                            self.facing * 7.0,
                            Weapon::Fan,
                        ));
                    }
                }
                Weapon::Sword => {
                    cue_se_pick(&mut self.cues, "SE_MainWeapon_SwordSlash_", swing);
                    // Melee arc: instant hit on enemies in front.
                    let px = self.player_x;
                    let dmg = Weapon::Sword.damage();
                    let mut outcomes = Vec::new();
                    for e in self.enemies.iter_mut() {
                        if e.state == EnemyState::Active
                            && (e.x - px) * self.facing > 0.0
                            && (e.x - px).abs() < 80.0
                        {
                            outcomes.push(hit_enemy(e, dmg));
                        }
                    }
                    for outcome in outcomes {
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
        let mut proj_outcomes = Vec::new();
        for p in &projs {
            for e in self.enemies.iter_mut() {
                if e.state == EnemyState::Active && (e.x - p.0).abs() < 22.0 {
                    proj_outcomes.push((p.3, hit_enemy(e, p.3.damage())));
                }
            }
        }
        for (weapon, outcome) in proj_outcomes {
            self.cue_hit(weapon, outcome);
        }
        self.projectiles = projs;
        // Enemy patrol (ESTATE behaviour over recovered
        // speed: patrol displacement is speed * 30 px/s, an
        // estate patrol factor over the recovered walk speed).
        // Contact damage is not modelled in this build: the
        // recovered ATK values ride the tuning rows and the
        // extract loop, and player-damage numbers live in the
        // R1 FSM tail — named here rather than invented.
        for e in self.enemies.iter_mut() {
            if e.state != EnemyState::Active {
                continue;
            }
            e.x += e.dir * e.speed * 30.0 * DT;
            if (e.x - e.home_x).abs() > 90.0 {
                e.dir = -e.dir;
            }
        }
        // Extract. The lift is the bank's charm-lift cue; the
        // EXP gain cue rides it (the extract grants EXP/souls
        // in the recovered loop) — an estate cue pairing, the
        // two names themselves exact in the bank.
        if input.extract {
            if let Some(i) = self.nearest_extractable() {
                let class = self.enemies[i].class;
                self.enemies[i].state = EnemyState::Extracted;
                self.state.record_extract(class);
                self.extracts_this_stage += 1;
                cue_se(&mut self.cues, "SE_LiftCharm");
                cue_se(&mut self.cues, "SE_Get_EXP");
                // Act 2 prologue-dialogue trigger: the first
                // Elite-threshold grant asks the front-end to
                // open the prologue group. Once only — the
                // request flag latches.
                if !self.prologue_dialogue_requested
                    && self
                        .state
                        .achievements
                        .iter()
                        .any(|a| a == "SexExtractElite")
                {
                    self.prologue_dialogue_requested = true;
                    self.dialogue_request = Some(PROLOGUE_DIALOGUE_GROUP);
                }
            }
        }
        // Act 2 ending: every spawned enemy extracted and the
        // prologue dialogue played to its end completes the
        // prologue — the story flag and achievement land and
        // the run reaches the Done screen by play. Before this
        // act the Done screen was reachable only by the
        // autoplay driver's fiat after its save/reload beat.
        if self.prologue_dialogue_done
            && self
                .enemies
                .iter()
                .all(|e| e.state == EnemyState::Extracted)
        {
            self.state.complete_prologue();
            self.screen = Screen::Done;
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
            if group == PROLOGUE_DIALOGUE_GROUP {
                self.prologue_dialogue_done = true;
            }
            self.dialogue = None;
            self.screen = Screen::Stage;
        }
        done
    }

    /// Sound a landed hit: the weapon family's hit cue, plus
    /// the charm cue on the exact tick an enemy crosses into
    /// Charmed. A Downed transition carries no generic cue —
    /// the bank's down/death sounds are per-character names
    /// this layer does not guess at.
    fn cue_hit(&mut self, weapon: Weapon, outcome: HitOutcome) {
        let swing = self.swing;
        match weapon {
            Weapon::Shot => cue_se_pick(&mut self.cues, "SE_MainWeapon_BulletHit_", swing),
            Weapon::Sword => cue_se_pick(&mut self.cues, "SE_MainWeapon_SwordHit_", swing),
            Weapon::Fan => cue_se(&mut self.cues, "SE_MainWeapon_FanFire_Hit"),
        }
        if outcome == HitOutcome::Charmed {
            cue_se(&mut self.cues, "SE_IntoCharm");
        }
    }
}

/// What one landed hit did to the enemy.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum HitOutcome {
    Hit,
    Downed,
    Charmed,
}

fn hit_enemy(e: &mut Enemy, dmg: u32) -> HitOutcome {
    e.hp -= dmg as i64;
    e.charm = (e.charm + ESTATE_CHARM_PER_HIT).min(100);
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

impl Default for Game {
    fn default() -> Self {
        Game::new()
    }
}
