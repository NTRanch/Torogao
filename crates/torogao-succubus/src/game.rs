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
}

impl Dialogue {
    pub fn new(group_index: usize, texts: Vec<String>) -> Dialogue {
        let mut d = Dialogue {
            group_index,
            line_index: 0,
            texts,
            voice: VoiceChannel::new(),
            finished: false,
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
        // Exclusive voice channel semantics, modelled: a wired
        // voice line stops the channel's current line. The
        // event id is the estate's modelling id for the line
        // (audio itself is residual R3, never sounded).
        if let Some(w) = self.wire() {
            if w.has_voice {
                let id = 6001 + (self.group_index as u32) * 16 + self.line_index as u32 % 16;
                self.voice.play(id);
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
    }

    pub fn open_dialogue(&mut self, group_index: usize, texts: Vec<String>) {
        self.dialogue = Some(Dialogue::new(group_index, texts));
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
        if input.jump && self.on_ground {
            self.vy = -ESTATE_PLAYER_JUMP_VELOCITY * PX_PER_UNIT;
            self.on_ground = false;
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
        // Attack.
        if input.attack && self.attack_cooldown == 0 {
            self.attack_cooldown = 12;
            match self.weapon {
                Weapon::Shot => {
                    self.projectiles.push((
                        self.player_x + self.facing * 20.0,
                        self.player_y - 40.0,
                        self.facing * 9.0,
                        Weapon::Shot,
                    ));
                }
                Weapon::Fan => {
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
                    // Melee arc: instant hit on enemies in front.
                    let px = self.player_x;
                    let dmg = Weapon::Sword.damage();
                    for e in self.enemies.iter_mut() {
                        if e.state == EnemyState::Active
                            && (e.x - px) * self.facing > 0.0
                            && (e.x - px).abs() < 80.0
                        {
                            hit_enemy(e, dmg);
                        }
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
        for p in &projs {
            for e in self.enemies.iter_mut() {
                if e.state == EnemyState::Active && (e.x - p.0).abs() < 22.0 {
                    hit_enemy(e, p.3.damage());
                }
            }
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
        // Extract.
        if input.extract {
            if let Some(i) = self.nearest_extractable() {
                let class = self.enemies[i].class;
                self.enemies[i].state = EnemyState::Extracted;
                self.state.record_extract(class);
                self.extracts_this_stage += 1;
            }
        }
    }

    pub fn advance_dialogue(&mut self) -> bool {
        let done = match &mut self.dialogue {
            Some(d) => d.advance(),
            None => return true,
        };
        if done {
            self.dialogue = None;
            self.screen = Screen::Stage;
        }
        done
    }
}

fn hit_enemy(e: &mut Enemy, dmg: u32) {
    e.hp -= dmg as i64;
    e.charm = (e.charm + ESTATE_CHARM_PER_HIT).min(100);
    if e.hp <= 0 {
        e.state = EnemyState::Downed;
    } else if e.charm >= 100 {
        e.state = EnemyState::Charmed;
    }
}

impl Default for Game {
    fn default() -> Self {
        Game::new()
    }
}
