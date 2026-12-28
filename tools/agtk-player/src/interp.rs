//! PGMMV project interpreter — executes the real project data:
//! object action programs (command lists), prioritised links with
//! input + condition gating, common-action programs, animation
//! motion playback over the data's own timeline tracks (wall / hit /
//! attack / connect areas), tile-wall physics, and engine-level
//! damage. Presentation is transcript/state only (the build's
//! terminal class); sound commands are transcript lines.
//!
//! Conventions (from the title's own prepare.js):
//! - Time is Duration300 (1 unit = 1/300 s). A frame step advances
//!   10 units in mode30Fps projects, else 5.
//! - Object refs: 0 project common, -1 unset, -2 self, -3 other than
//!   self, -4 child, -5 locked, -6 touched, -7 parent.
//! - Qualifiers: -1 single, -2 whole.
//! - System object switches 1..=11 and variables 1..=38 mirror the
//!   instance fields (HP = var 2, MaxHP = var 3, X = var 9, ...).
//! - Coordinates are the project's own (y-down, pixels); physics
//!   magnitudes match the arena core's integrator (velocity unit =
//!   px per 1/60 s, integrated per Duration300 tick).

use crate::json::Json;
use crate::project::*;

/// SplitMix64 deterministic RNG (the estate cleanroom's Rng,
/// carried here so the interpreter has no engine-module seam).
#[derive(Clone, Debug)]
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
}
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

// prepare.js constants
pub const REF_COMMON: i64 = 0;
pub const REF_UNSET: i64 = -1;
pub const REF_SELF: i64 = -2;
pub const REF_OTHER: i64 = -3;
pub const REF_CHILD: i64 = -4;
pub const REF_LOCKED: i64 = -5;
pub const REF_TOUCHED: i64 = -6;
pub const REF_PARENT: i64 = -7;
pub const QUAL_SINGLE: i64 = -1;
pub const QUAL_WHOLE: i64 = -2;

pub const DIR_BOTTOM: i64 = 1 << 2;
pub const DIR_LEFT: i64 = 1 << 4;
pub const DIR_RIGHT: i64 = 1 << 6;
pub const DIR_TOP: i64 = 1 << 8;

// system switch ids
pub const SW_INVINCIBLE: i64 = 1;
pub const SW_DISABLED: i64 = 6;
// system variable ids
pub const VAR_HP: i64 = 2;
pub const VAR_MAX_HP: i64 = 3;
pub const VAR_MIN_ATK: i64 = 4;
pub const VAR_MAX_ATK: i64 = 5;
pub const VAR_DAMAGE_RATIO: i64 = 6;
pub const VAR_X: i64 = 9;
pub const VAR_Y: i64 = 10;
pub const VAR_VX: i64 = 11;
pub const VAR_VY: i64 = 12;
pub const VAR_INVINCIBLE_DUR: i64 = 17;
pub const VAR_INSTANCE_ID: i64 = 19;

#[derive(Clone, Debug, Default)]
pub struct InputState {
    /// Operation key ids currently held (prepare.js operationKeys).
    pub keys: Vec<i64>,
    /// Direction input bitmask (prepare.js direction bits).
    pub dir: i64,
}

impl InputState {
    pub fn key_down(&self, id: i64) -> bool {
        self.keys.contains(&id)
    }
}

#[derive(Clone)]
pub struct Runner {
    pub cmds: Rc<Vec<Cmd>>,
    pub pc: usize,
    pub wait_until: i64,
    pub done: bool,
    /// Origin label for transcripts: "action <id>" / "common <id>".
    pub label: String,
}

impl Runner {
    pub fn new(cmds: Rc<Vec<Cmd>>, label: String) -> Self {
        Runner {
            cmds,
            pc: 0,
            wait_until: 0,
            done: false,
            label,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct AnimState {
    pub anim_id: i64,
    pub motion_id: i64,
    pub direction_id: i64,
    pub frame_idx: usize,
    pub frame_elapsed: i64,
    pub loops_done: i64,
    pub finished: bool,
}

#[derive(Clone, Debug, Default)]
pub enum MoveMode {
    #[default]
    None,
    /// templateMove / objectMove timed movement.
    Timed {
        kind: i64,
        until: i64,
        vx: f64,
        vy: f64,
        target_uid: Option<u64>,
    },
}

#[derive(Clone, Debug, Default)]
pub struct Touch {
    pub left: bool,
    pub right: bool,
    pub top: bool,
    pub bottom: bool,
}

impl Touch {
    pub fn any(&self) -> bool {
        self.left || self.right || self.top || self.bottom
    }
}

pub struct Instance {
    pub uid: u64,
    pub object_id: i64,
    pub part_id: i64,
    /// Scene-part layer index at spawn (the plugin API reads it;
    /// the interpreter's own movement does not use layers).
    pub layer_index: i64,
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
    pub facing: i64,
    pub action_id: i64,
    pub prev_action_id: i64,
    pub action_started: i64,
    pub runner: Option<Runner>,
    pub common_runners: Vec<(i64, Runner)>,
    pub anim: AnimState,
    pub switches: HashMap<i64, bool>,
    pub vars: HashMap<i64, f64>,
    pub prev_switches: HashMap<i64, bool>,
    pub lock_target: Option<u64>,
    pub parent: Option<u64>,
    pub alive: bool,
    pub visible: bool,
    pub invincible_until: i64,
    pub move_mode: MoveMode,
    pub touch: Touch,
    pub on_ground: bool,
    pub hit_this_frame: bool,
    pub attacked_this_frame: bool,
    pub last_hit_tick: i64,
    pub overrides: Rc<HashMap<i64, Rc<Vec<Cmd>>>>,
    pub common_overrides: Rc<HashMap<i64, Rc<Vec<Cmd>>>>,
    pub disappear_cmds: Rc<Vec<Cmd>>,
}

impl Instance {
    pub fn get_switch(&self, proj: &Project, id: i64) -> bool {
        if let Some(v) = self.switches.get(&id) {
            return *v;
        }
        let o = &proj.objects[&self.object_id];
        if let Some(d) = o.switches.iter().find(|d| d.id == id) {
            return d.initial;
        }
        if let Some(d) = proj.switches.iter().find(|d| d.id == id) {
            return d.initial;
        }
        false
    }
    pub fn get_var(&self, proj: &Project, id: i64) -> f64 {
        match id {
            VAR_HP => return self.vars.get(&VAR_HP).copied().unwrap_or(0.0),
            VAR_X => return self.x,
            VAR_Y => return self.y,
            VAR_VX => return self.vx,
            VAR_VY => return self.vy,
            VAR_INSTANCE_ID => return self.uid as f64,
            _ => {}
        }
        if let Some(v) = self.vars.get(&id) {
            return *v;
        }
        let o = &proj.objects[&self.object_id];
        if let Some(d) = o.variables.iter().find(|d| d.id == id) {
            return d.initial;
        }
        if let Some(d) = proj.variables.iter().find(|d| d.id == id) {
            return d.initial;
        }
        0.0
    }
    pub fn hp(&self) -> f64 {
        self.vars.get(&VAR_HP).copied().unwrap_or(0.0)
    }
}

pub struct Timer {
    pub owner_uid: u64,
    pub obj_ref: i64,
    pub qualifier: i64,
    pub var_id: i64,
    pub start_tick: i64,
    pub count_up: bool,
    pub second_type: i64,
    pub second300: i64,
    pub running: bool,
}

pub struct World<'p> {
    pub proj: &'p Project,
    pub tick: i64,
    pub frame_no: i64,
    pub rng: Rng,
    pub instances: Vec<Instance>,
    pub next_uid: u64,
    pub g_switches: HashMap<i64, bool>,
    pub g_vars: HashMap<i64, f64>,
    pub prev_g_switches: HashMap<i64, bool>,
    pub scene_id: i64,
    pub link_prev: HashMap<(u64, i64), bool>,
    pub log: Vec<String>,
    pub exec_counts: BTreeMap<i64, u64>,
    pub cond_counts: BTreeMap<i64, u64>,
    pub input: InputState,
    pub prev_input: InputState,
    pub plugins: crate::plugins::PluginState,
    /// The plugin JavaScript host (G-T21), when attached.
    pub js: Option<crate::js::JsHost>,
    pub timers: Vec<Timer>,
    pub current_bgm: Option<i64>,
    pub game_speed: f64,
    pub pending_scene: Option<i64>,
    /// Serialised save data (family key structure) — set by save
    /// operations, consumed by loadFile and the save round-trip.
    pub save_data: Option<Json>,
    /// Virtual wall-clock (seconds since a fixed epoch) for the
    /// time plugins; deterministic.
    pub clock_base: i64,
}

impl<'p> World<'p> {
    pub fn new(proj: &'p Project, seed: u64) -> Self {
        let mut g_switches = HashMap::new();
        let mut g_vars = HashMap::new();
        for d in &proj.switches {
            g_switches.insert(d.id, d.initial);
        }
        for d in &proj.variables {
            g_vars.insert(d.id, d.initial);
        }
        World {
            proj,
            tick: 0,
            frame_no: 0,
            rng: Rng(seed),
            instances: Vec::new(),
            next_uid: 1,
            prev_g_switches: g_switches.clone(),
            g_switches,
            g_vars,
            scene_id: -1,
            link_prev: HashMap::new(),
            log: Vec::new(),
            exec_counts: BTreeMap::new(),
            cond_counts: BTreeMap::new(),
            input: InputState::default(),
            prev_input: InputState::default(),
            plugins: crate::plugins::PluginState::default(),
            js: None,
            timers: Vec::new(),
            current_bgm: None,
            game_speed: 100.0,
            pending_scene: None,
            save_data: None,
            clock_base: 1_651_017_600, // 2022-04-27T00:00:00Z, the title's own date easter egg
        }
    }

    pub fn step300(&self) -> i64 {
        if self.proj.mode30fps { 10 } else { 5 }
    }

    pub fn log_line(&mut self, s: String) {
        self.log
            .push(format!("[t{} f{}] {}", self.tick, self.frame_no, s));
    }

    pub fn obj(&self, id: i64) -> &Obj {
        &self.proj.objects[&id]
    }

    /// Agtk.reset (plugins 013/015/028): restore project-common
    /// stores to their initial values, clear timers and plugin
    /// state, and reload the current scene.
    pub fn reset_game(&mut self) {
        self.g_switches = self
            .proj
            .switches
            .iter()
            .map(|d| (d.id, d.initial))
            .collect();
        self.g_vars = self
            .proj
            .variables
            .iter()
            .map(|d| (d.id, d.initial))
            .collect();
        self.timers.clear();
        self.plugins = crate::plugins::PluginState::default();
        let sid = self.scene_id;
        if sid >= 0 {
            self.load_scene(sid);
        }
    }

    // ---- scope resolution -------------------------------------------

    /// Resolve an object reference to instance indices.
    pub fn resolve(&self, self_uid: u64, obj_ref: i64, qualifier: i64) -> Vec<usize> {
        let me = self.instances.iter().position(|i| i.uid == self_uid);
        match obj_ref {
            REF_COMMON | REF_UNSET => Vec::new(),
            REF_SELF => me.into_iter().collect(),
            REF_PARENT => me
                .and_then(|m| self.instances[m].parent)
                .and_then(|p| self.instances.iter().position(|i| i.uid == p))
                .into_iter()
                .collect(),
            REF_LOCKED => me
                .and_then(|m| self.instances[m].lock_target)
                .and_then(|p| self.instances.iter().position(|i| i.uid == p))
                .into_iter()
                .collect(),
            REF_CHILD => {
                let mut out = Vec::new();
                if let Some(m) = me {
                    let uid = self.instances[m].uid;
                    for (idx, i) in self.instances.iter().enumerate() {
                        if i.parent == Some(uid) && i.alive {
                            out.push(idx);
                        }
                    }
                }
                out
            }
            REF_OTHER => {
                let mut out = Vec::new();
                for (idx, i) in self.instances.iter().enumerate() {
                    if i.uid != self_uid && i.alive {
                        out.push(idx);
                    }
                }
                out
            }
            REF_TOUCHED => Vec::new(), // resolved contextually by conditions
            id if id > 0 => {
                let mut out: Vec<usize> = self
                    .instances
                    .iter()
                    .enumerate()
                    .filter(|(_, i)| i.object_id == id && i.alive)
                    .map(|(idx, _)| idx)
                    .collect();
                if qualifier == QUAL_SINGLE && out.len() > 1 {
                    out.truncate(1);
                }
                out
            }
            _ => Vec::new(),
        }
    }

    pub fn get_switch_scoped(
        &self,
        self_uid: u64,
        obj_ref: i64,
        qualifier: i64,
        switch_id: i64,
    ) -> bool {
        if obj_ref == REF_COMMON {
            if let Some(v) = self.g_switches.get(&switch_id) {
                return *v;
            }
            return self
                .proj
                .switches
                .iter()
                .find(|d| d.id == switch_id)
                .map(|d| d.initial)
                .unwrap_or(false);
        }
        let idxs = self.resolve(self_uid, obj_ref, qualifier);
        if qualifier == QUAL_WHOLE {
            return idxs
                .iter()
                .any(|&i| self.instances[i].get_switch(self.proj, switch_id));
        }
        idxs.first()
            .map(|&i| self.instances[i].get_switch(self.proj, switch_id))
            .unwrap_or(false)
    }

    pub fn get_switch_scoped_prev(
        &self,
        self_uid: u64,
        obj_ref: i64,
        qualifier: i64,
        switch_id: i64,
    ) -> bool {
        if obj_ref == REF_COMMON {
            if let Some(v) = self.prev_g_switches.get(&switch_id) {
                return *v;
            }
            return self
                .proj
                .switches
                .iter()
                .find(|d| d.id == switch_id)
                .map(|d| d.initial)
                .unwrap_or(false);
        }
        let idxs = self.resolve(self_uid, obj_ref, qualifier);
        idxs.first()
            .map(|&i| {
                let inst = &self.instances[i];
                inst.prev_switches
                    .get(&switch_id)
                    .copied()
                    .unwrap_or_else(|| inst.get_switch(self.proj, switch_id))
            })
            .unwrap_or(false)
    }

    pub fn set_switch_scoped(
        &mut self,
        self_uid: u64,
        obj_ref: i64,
        qualifier: i64,
        switch_id: i64,
        value: bool,
    ) {
        if obj_ref == REF_COMMON {
            self.g_switches.insert(switch_id, value);
            return;
        }
        let idxs = self.resolve(self_uid, obj_ref, qualifier);
        for i in idxs {
            self.instances[i].switches.insert(switch_id, value);
        }
    }

    pub fn get_var_scoped(&self, self_uid: u64, obj_ref: i64, qualifier: i64, var_id: i64) -> f64 {
        if obj_ref == REF_COMMON {
            if let Some(v) = self.g_vars.get(&var_id) {
                return *v;
            }
            return self
                .proj
                .variables
                .iter()
                .find(|d| d.id == var_id)
                .map(|d| d.initial)
                .unwrap_or(0.0);
        }
        let idxs = self.resolve(self_uid, obj_ref, qualifier);
        idxs.first()
            .map(|&i| self.instances[i].get_var(self.proj, var_id))
            .unwrap_or(0.0)
    }

    pub fn set_var_scoped(
        &mut self,
        self_uid: u64,
        obj_ref: i64,
        qualifier: i64,
        var_id: i64,
        value: f64,
    ) {
        if obj_ref == REF_COMMON {
            self.g_vars.insert(var_id, value);
            return;
        }
        let idxs = self.resolve(self_uid, obj_ref, qualifier);
        for i in idxs {
            let inst = &mut self.instances[i];
            match var_id {
                VAR_X => inst.x = value,
                VAR_Y => inst.y = value,
                VAR_VX => inst.vx = value,
                VAR_VY => inst.vy = value,
                _ => {
                    inst.vars.insert(var_id, value);
                }
            }
        }
    }

    // ---- scene / instance lifecycle ---------------------------------

    pub fn load_scene(&mut self, scene_id: i64) {
        let proj = self.proj;
        let scene = match proj.scenes.iter().find(|s| s.id == scene_id) {
            Some(s) => s,
            None => {
                self.log_line(format!("scene {scene_id} not found"));
                return;
            }
        };
        self.instances.clear();
        self.scene_id = scene_id;
        self.log_line(format!("scene {} '{}' loaded", scene.id, scene.name));
        if scene.bgm_id >= 0 {
            self.current_bgm = Some(scene.bgm_id);
            let name = proj
                .bgm_names
                .get(&scene.bgm_id)
                .cloned()
                .unwrap_or_default();
            self.log_line(format!("bgm {} '{}'", scene.bgm_id, name));
        }
        let parts: Vec<Part> = scene.parts.clone();
        for part in &parts {
            if proj.objects.contains_key(&part.object_id) {
                self.spawn_from_part(part);
            }
        }
    }

    pub fn spawn_from_part(&mut self, part: &Part) -> u64 {
        let proj = self.proj;
        let o = &proj.objects[&part.object_id];
        let mut overrides: HashMap<i64, Rc<Vec<Cmd>>> = HashMap::new();
        for (aid, cmds) in &part.overrides {
            overrides.insert(*aid, Rc::new(cmds.clone()));
        }
        let mut common_overrides: HashMap<i64, Rc<Vec<Cmd>>> = HashMap::new();
        for (aid, cmds) in &part.common_overrides {
            common_overrides.insert(*aid, Rc::new(cmds.clone()));
        }
        let uid = self.next_uid;
        self.next_uid += 1;
        let mut vars: HashMap<i64, f64> = HashMap::new();
        vars.insert(VAR_HP, o.hp);
        vars.insert(VAR_MAX_HP, o.max_hp);
        vars.insert(VAR_MIN_ATK, o.min_attack);
        vars.insert(VAR_MAX_ATK, o.max_attack);
        vars.insert(VAR_DAMAGE_RATIO, 100.0);
        let action_id = if part.initial_action_id >= 0 {
            part.initial_action_id
        } else {
            o.initial_action_id
        };
        let mut inst = Instance {
            uid,
            object_id: part.object_id,
            part_id: part.id,
            layer_index: part.layer_index,
            x: part.x,
            y: part.y,
            vx: 0.0,
            vy: 0.0,
            facing: DIR_RIGHT,
            action_id: -1,
            prev_action_id: -1,
            action_started: self.tick,
            runner: None,
            common_runners: Vec::new(),
            anim: AnimState {
                anim_id: o.animation_id,
                ..Default::default()
            },
            switches: HashMap::new(),
            vars,
            prev_switches: HashMap::new(),
            lock_target: None,
            parent: None,
            alive: true,
            visible: part.visible,
            invincible_until: 0,
            move_mode: MoveMode::None,
            touch: Touch::default(),
            on_ground: false,
            hit_this_frame: false,
            attacked_this_frame: false,
            last_hit_tick: -1_000_000,
            overrides: Rc::new(overrides),
            common_overrides: Rc::new(common_overrides),
            disappear_cmds: Rc::new(part.disappear.clone()),
        };
        for d in &o.switches {
            inst.prev_switches.insert(d.id, d.initial);
        }
        self.instances.push(inst);
        let idx = self.instances.len() - 1;
        self.set_action(idx, action_id);
        uid
    }

    pub fn spawn_object(
        &mut self,
        object_id: i64,
        x: f64,
        y: f64,
        action_id: i64,
        parent: Option<u64>,
    ) -> Option<u64> {
        if !self.proj.objects.contains_key(&object_id) {
            return None;
        }
        let part = Part {
            id: -1,
            object_id,
            name: String::new(),
            x,
            y,
            initial_action_id: action_id,
            layer_index: 0,
            visible: true,
            overrides: HashMap::new(),
            common_overrides: HashMap::new(),
            disappear: Vec::new(),
        };
        let uid = self.spawn_from_part(&part);
        if let Some(i) = self.instances.iter_mut().find(|i| i.uid == uid) {
            i.parent = parent;
        }
        Some(uid)
    }

    pub fn idx_of(&self, uid: u64) -> Option<usize> {
        self.instances.iter().position(|i| i.uid == uid)
    }

    /// Change an instance's action: restart its program (scene
    /// override wins over the object definition), reset its
    /// animation to the action's motion/direction.
    pub fn set_action(&mut self, idx: usize, action_id: i64) {
        let proj = self.proj;
        let inst = &mut self.instances[idx];
        let o = &proj.objects[&inst.object_id];
        let def = match o.actions.get(&action_id) {
            Some(d) => d,
            None => return,
        };
        inst.prev_action_id = inst.action_id;
        inst.action_id = action_id;
        inst.action_started = self.tick;
        // The OBJECT DEFINITION's program governs execution. The
        // scene part's actionCommandListObject is an editor-side
        // copy (never longer than the def in 341k comparisons
        // across both builds, and override-governs deadlocks
        // v1.0.6's INI_Setting opening) — see the title record.
        let cmds = Rc::new(def.commands.clone());
        inst.runner = Some(Runner::new(cmds, format!("action {action_id}")));
        // animation
        if def.motion_id >= 0 {
            inst.anim.motion_id = def.motion_id;
        }
        if def.direction_id >= 0 {
            inst.anim.direction_id = def.direction_id;
        }
        inst.anim.frame_idx = 0;
        inst.anim.frame_elapsed = 0;
        inst.anim.loops_done = 0;
        inst.anim.finished = false;
    }

    pub fn current_direction<'a>(&'a self, inst: &Instance) -> Option<&'a Direction> {
        let anim = self.proj.animations.get(&inst.anim.anim_id)?;
        let motion = anim.motions.get(&inst.anim.motion_id)?;
        if motion.directions.is_empty() {
            return None;
        }
        if let Some(d) = motion
            .directions
            .iter()
            .find(|d| d.id == inst.anim.direction_id)
        {
            return Some(d);
        }
        motion
            .directions
            .iter()
            .find(|d| d.direction_bit == inst.facing)
            .or_else(|| motion.directions.first())
    }

    // ---- frame step ---------------------------------------------------

    pub fn frame(&mut self) {
        let step = self.step300();
        self.tick += step;
        self.frame_no += 1;
        // plugin update hooks (dt in seconds)
        crate::plugins::update_hooks(self, step as f64 / 300.0);
        // timers write their variables
        let timer_vals: Vec<(u64, i64, i64, i64, f64)> = self
            .timers
            .iter()
            .filter(|t| t.running)
            .map(|t| {
                let elapsed300 = self.tick - t.start_tick;
                let val = if t.second_type == 1 {
                    (elapsed300 / 300) as f64
                } else {
                    elapsed300 as f64
                };
                let val = if t.count_up {
                    val
                } else {
                    let total = if t.second_type == 1 {
                        (t.second300 / 300) as f64
                    } else {
                        t.second300 as f64
                    };
                    (total - val).max(0.0)
                };
                (t.owner_uid, t.obj_ref, t.qualifier, t.var_id, val)
            })
            .collect();
        for (owner, obj_ref, qual, var_id, val) in timer_vals {
            self.set_var_scoped(owner, obj_ref, qual, var_id, val);
        }
        let n = self.instances.len();
        for idx in 0..n {
            if !self.instances[idx].alive {
                continue;
            }
            if self.instances[idx]
                .switches
                .get(&SW_DISABLED)
                .copied()
                .unwrap_or(false)
            {
                continue;
            }
            self.step_instance(idx, step);
        }
        self.combat(step);
        // snapshot switch stores for edge conditions
        self.prev_g_switches = self.g_switches.clone();
        for inst in &mut self.instances {
            inst.prev_switches = inst.switches.clone();
            inst.hit_this_frame = false;
            inst.attacked_this_frame = false;
        }
        self.prev_input = self.input.clone();
        if let Some(sid) = self.pending_scene.take() {
            self.load_scene(sid);
        }
    }

    fn step_instance(&mut self, idx: usize, step: i64) {
        // animation advance
        self.advance_anim(idx, step);
        // main program
        self.run_runner(idx, None);
        // common programs: check links, run active runners
        self.step_common(idx);
        // links of the current action
        self.eval_links(idx);
        // physics
        self.physics(idx, step);
    }

    fn advance_anim(&mut self, idx: usize, step: i64) {
        let (frame_counts, infinite, loop_count) = {
            let inst = &self.instances[idx];
            let dir = match self.current_direction(inst) {
                Some(d) => d,
                None => return,
            };
            if dir.frames.is_empty() {
                return;
            }
            let counts: Vec<i64> = dir.frames.iter().map(|f| f.count300).collect();
            let (inf, lc) = self
                .proj
                .animations
                .get(&inst.anim.anim_id)
                .and_then(|a| a.motions.get(&inst.anim.motion_id))
                .map(|m| (m.infinite_loop, m.loop_count))
                .unwrap_or((false, 1));
            (counts, inf, lc)
        };
        let inst = &mut self.instances[idx];
        if inst.anim.finished {
            return;
        }
        inst.anim.frame_elapsed += step;
        loop {
            let cur = frame_counts[inst.anim.frame_idx].max(1);
            if inst.anim.frame_elapsed < cur {
                break;
            }
            inst.anim.frame_elapsed -= cur;
            if inst.anim.frame_idx + 1 < frame_counts.len() {
                inst.anim.frame_idx += 1;
            } else if infinite || inst.anim.loops_done + 1 < loop_count.max(1) {
                inst.anim.loops_done += 1;
                inst.anim.frame_idx = 0;
            } else {
                inst.anim.finished = true;
                break;
            }
        }
    }

    fn physics(&mut self, idx: usize, step: i64) {
        let proj = self.proj;
        let scene = proj.scenes.iter().find(|s| s.id == self.scene_id);
        let (tile_w, tile_h) = (proj.tile_w, proj.tile_h);
        // snapshot the move target's position before the mutable borrow
        let target_pos: Option<(f64, f64)> = match &self.instances[idx].move_mode {
            MoveMode::Timed { target_uid, .. } => target_uid
                .and_then(|u| self.idx_of(u))
                .map(|t| (self.instances[t].x, self.instances[t].y)),
            MoveMode::None => None,
        };
        let inst = &mut self.instances[idx];
        let o = &proj.objects[&inst.object_id];
        let action = o.actions.get(&inst.action_id);
        let gravity_pct = action.map(|a| a.gravity_pct).unwrap_or(100.0);
        // movement modes
        let expired =
            matches!(&inst.move_mode, MoveMode::Timed { until, .. } if self.tick >= *until);
        if expired {
            inst.move_mode = MoveMode::None;
            inst.vx = 0.0;
        } else {
            match &inst.move_mode {
                MoveMode::Timed { kind, vx, vy, .. } => match kind {
                    4 => {
                        // near target
                        if let Some((tx, _)) = target_pos {
                            let dx = tx - inst.x;
                            inst.vx = if dx.abs() < 1.0 {
                                0.0
                            } else {
                                o.h_move * dx.signum()
                            };
                            inst.facing = if dx >= 0.0 { DIR_RIGHT } else { DIR_LEFT };
                        }
                    }
                    5 => {
                        if let Some((tx, _)) = target_pos {
                            let dx = inst.x - tx;
                            inst.vx = o.h_move * dx.signum();
                            inst.facing = if dx >= 0.0 { DIR_RIGHT } else { DIR_LEFT };
                        }
                    }
                    3 => {
                        inst.vx = *vx;
                        if *vy != 0.0 {
                            inst.vy = *vy;
                        }
                    }
                    _ => {
                        inst.vx = *vx;
                        if *vy != 0.0 {
                            inst.vy = *vy;
                        }
                    }
                },
                MoveMode::None => {}
            }
        }
        // gravity (per Duration300 tick integration, arena-consistent)
        if o.gravity != 0.0 {
            let g = o.gravity * (gravity_pct / 100.0);
            for _ in 0..step {
                inst.vy += g * (1.0 / 300.0) * 60.0;
                if o.limit_fall && inst.vy > o.fall_clamp {
                    inst.vy = o.fall_clamp;
                }
            }
        }
        let dx = inst.vx * (step as f64) * (1.0 / 300.0) * 60.0;
        let dy = inst.vy * (step as f64) * (1.0 / 300.0) * 60.0;
        inst.touch = Touch::default();
        if !o.collide_tile {
            inst.x += dx;
            inst.y += dy;
            inst.on_ground = false;
            return;
        }
        let walls: &HashMap<(i64, i64), u8> = match scene {
            Some(s) => &s.walls,
            None => {
                inst.x += dx;
                inst.y += dy;
                return;
            }
        };
        // collision box: wall track area if present, else action box
        let (bx, by, bw, bh) = self.wall_box(idx);
        let inst = &mut self.instances[idx];
        // X axis: collide_axis returns the corrected box origin.
        if dx != 0.0 {
            let rect = (inst.x + dx + bx, inst.y + by, bw, bh);
            if let Some(box_x) = collide_axis(walls, rect, tile_w, tile_h, true, dx > 0.0) {
                inst.x = box_x - bx;
                if dx > 0.0 {
                    inst.touch.right = true;
                } else {
                    inst.touch.left = true;
                }
                inst.vx = 0.0;
            } else {
                inst.x += dx;
            }
        }
        // Y axis
        inst.on_ground = false;
        if dy != 0.0 {
            let rect = (inst.x + bx, inst.y + dy + by, bw, bh);
            if let Some(box_y) = collide_axis(walls, rect, tile_w, tile_h, false, dy > 0.0) {
                inst.y = box_y - by;
                if dy > 0.0 {
                    inst.touch.bottom = true;
                    inst.on_ground = true;
                } else {
                    inst.touch.top = true;
                }
                inst.vy = 0.0;
            } else {
                inst.y += dy;
            }
        }
        // bound movement (templateMove kind 2): reverse on wall touch
        if let MoveMode::Timed { kind: 2, vx, .. } = &mut inst.move_mode
            && (inst.touch.left || inst.touch.right)
        {
            *vx = -*vx;
            inst.facing = if inst.facing == DIR_LEFT {
                DIR_RIGHT
            } else {
                DIR_LEFT
            };
        }
    }

    fn wall_box(&self, idx: usize) -> (f64, f64, f64, f64) {
        let inst = &self.instances[idx];
        if let Some(dir) = self.current_direction(inst)
            && let Some(a) = dir.area_at(0, inst.anim.frame_idx as i64)
        {
            let (x, w) = flip_x(inst, a.x, a.w);
            return (x, a.y, w, a.h);
        }
        let o = &self.proj.objects[&inst.object_id];
        let a = o.actions.get(&inst.action_id);
        let (w, h) = a.map(|a| (a.width, a.height)).unwrap_or((24.0, 24.0));
        (-w / 2.0, -h, w, h)
    }

    pub fn hit_box(&self, idx: usize) -> Option<(f64, f64, f64, f64)> {
        let inst = &self.instances[idx];
        let dir = self.current_direction(inst)?;
        if let Some(a) = dir.area_at(1, inst.anim.frame_idx as i64) {
            let (x, w) = flip_x(inst, a.x, a.w);
            return Some((inst.x + x, inst.y + a.y, w, a.h));
        }
        let (x, y, w, h) = self.wall_box(idx);
        Some((inst.x + x, inst.y + y, w, h))
    }

    pub fn attack_box(&self, idx: usize) -> Option<(f64, f64, f64, f64)> {
        let inst = &self.instances[idx];
        let dir = self.current_direction(inst)?;
        let a = dir.area_at(2, inst.anim.frame_idx as i64)?;
        let (x, w) = flip_x(inst, a.x, a.w);
        Some((inst.x + x, inst.y + a.y, w, a.h))
    }

    fn combat(&mut self, _step: i64) {
        let n = self.instances.len();
        let mut hits: Vec<(usize, usize)> = Vec::new();
        for a in 0..n {
            if !self.instances[a].alive {
                continue;
            }
            let ab = match self.attack_box(a) {
                Some(b) => b,
                None => continue,
            };
            for t in 0..n {
                if a == t || !self.instances[t].alive {
                    continue;
                }
                let ao = &self.proj.objects[&self.instances[a].object_id];
                let to = &self.proj.objects[&self.instances[t].object_id];
                if ao.group == to.group && ao.group >= 0 {
                    continue;
                }
                if let Some(hb) = self.hit_box(t)
                    && rects_overlap(ab, hb)
                {
                    hits.push((a, t));
                }
            }
        }
        for (a, t) in hits {
            self.instances[a].attacked_this_frame = true;
            self.apply_hit(a, t);
        }
    }

    fn apply_hit(&mut self, a: usize, t: usize) {
        let tick = self.tick;
        {
            let target = &self.instances[t];
            if target
                .switches
                .get(&SW_INVINCIBLE)
                .copied()
                .unwrap_or(false)
            {
                return;
            }
            if tick < target.invincible_until {
                return;
            }
            if target.hp() <= 0.0 {
                return;
            }
        }
        let ao = &self.proj.objects[&self.instances[a].object_id];
        // Attack values live in the attacker's system variables
        // (4 = MinimumAttack, 5 = MaximumAttack), which plugins
        // such as 037 scale per instance; the object definition
        // only seeds them.
        let (min_atk, max_atk, variation, crit, crit_inc, crit_ratio) = (
            self.instances[a].get_var(self.proj, VAR_MIN_ATK),
            self.instances[a].get_var(self.proj, VAR_MAX_ATK),
            ao.damage_variation,
            ao.critical,
            ao.critical_incidence,
            ao.critical_ratio,
        );
        let ratio = self.instances[a].get_var(self.proj, VAR_DAMAGE_RATIO);
        let span = (max_atk - min_atk).max(0.0);
        let mut dmg = min_atk + (self.rng.next() % 1000) as f64 / 1000.0 * span;
        if variation > 0.0 {
            let v = (self.rng.next() % 2000) as f64 / 1000.0 - 1.0; // -1..1
            dmg *= 1.0 + v * variation / 100.0;
        }
        dmg *= ratio / 100.0;
        if crit && ((self.rng.next() % 100) as f64) < crit_inc {
            dmg *= crit_ratio / 100.0;
        }
        let dmg = dmg.floor().max(0.0);
        let target = &mut self.instances[t];
        target.hit_this_frame = true;
        target.last_hit_tick = tick;
        let new_hp = (target.hp() - dmg).max(0.0);
        target.vars.insert(VAR_HP, new_hp);
        let to = &self.proj.objects[&target.object_id];
        if to.invincible_on_damaged && dmg > 0.0 {
            target.invincible_until = tick + to.invincible_duration300;
        }
        let (an, tn) = (
            self.proj.objects[&self.instances[a].object_id].name.clone(),
            self.proj.objects[&self.instances[t].object_id].name.clone(),
        );
        self.log_line(format!(
            "hit {} -> {} dmg {} hp {}",
            an, tn, dmg as i64, new_hp as i64
        ));
        if new_hp <= 0.0 && to.disappear_when_hp0 {
            self.kill_instance(t);
        }
    }

    pub fn kill_instance(&mut self, idx: usize) {
        let cmds = self.instances[idx].disappear_cmds.clone();
        if !cmds.is_empty() {
            let uid = self.instances[idx].uid;
            let r = Runner::new(cmds, "disappear".into());
            // run disappear program synchronously to completion
            // (bounded): waits are not honoured here.
            self.instances[idx].runner = Some(r);
            self.run_runner_sync(uid);
        }
        self.instances[idx].alive = false;
    }

    fn run_runner_sync(&mut self, uid: u64) {
        for _ in 0..10000 {
            let idx = match self.idx_of(uid) {
                Some(i) => i,
                None => return,
            };
            let done = self.instances[idx]
                .runner
                .as_ref()
                .map(|r| r.done)
                .unwrap_or(true);
            if done {
                return;
            }
            self.run_runner(idx, None);
            // if the runner is waiting, force-advance
            if let Some(r) = &mut self.instances[idx].runner
                && r.wait_until > self.tick
            {
                r.wait_until = self.tick;
            }
        }
    }
}

pub fn flip_x(inst: &Instance, x: f64, w: f64) -> (f64, f64) {
    if inst.facing == DIR_LEFT {
        (-(x + w), w)
    } else {
        (x, w)
    }
}

pub fn rects_overlap(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

/// Axis-separated tile collision. `rect` is the proposed wall box
/// (x, y, w, h) in world coords; returns the corrected instance
/// origin offset along the axis (as a replacement for the proposed
/// coordinate of the box's origin component) — implemented as:
/// returns Some(corrected box-origin coordinate along the axis).
fn collide_axis(
    walls: &HashMap<(i64, i64), u8>,
    rect: (f64, f64, f64, f64),
    tile_w: f64,
    tile_h: f64,
    x_axis: bool,
    positive: bool,
) -> Option<f64> {
    let (x, y, w, h) = rect;
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let cx0 = (x / tile_w).floor() as i64;
    let cy0 = (y / tile_h).floor() as i64;
    let cx1 = ((x + w - 0.001) / tile_w).floor() as i64;
    let cy1 = ((y + h - 0.001) / tile_h).floor() as i64;
    for cx in cx0..=cx1 {
        for cy in cy0..=cy1 {
            let bits = match walls.get(&(cx, cy)) {
                Some(b) => *b,
                None => continue,
            };
            // side bits: top 1, left 2, right 4, bottom 8
            let blocks = if x_axis {
                if positive {
                    bits & 2 != 0 // entering through the cell's left side
                } else {
                    bits & 4 != 0
                }
            } else if positive {
                bits & 1 != 0 // falling onto the cell's top
            } else {
                bits & 8 != 0
            };
            if blocks {
                return Some(if x_axis {
                    if positive {
                        cx as f64 * tile_w - w
                    } else {
                        (cx + 1) as f64 * tile_w
                    }
                } else if positive {
                    cy as f64 * tile_h - h
                } else {
                    (cy + 1) as f64 * tile_h
                });
            }
        }
    }
    None
}

// ---- execution half ---------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Flow {
    Next,
    Wait(i64),
    Break,
    LoopR,
}

#[derive(Clone, Copy, PartialEq)]
enum Slot {
    Main,
    Common(usize),
}

impl<'p> World<'p> {
    fn runner_ref(&self, idx: usize, slot: Slot) -> Option<&Runner> {
        match slot {
            Slot::Main => self.instances[idx].runner.as_ref(),
            Slot::Common(i) => self.instances[idx].common_runners.get(i).map(|(_, r)| r),
        }
    }

    fn runner_mut(&mut self, idx: usize, slot: Slot) -> Option<&mut Runner> {
        match slot {
            Slot::Main => self.instances[idx].runner.as_mut(),
            Slot::Common(i) => self.instances[idx]
                .common_runners
                .get_mut(i)
                .map(|(_, r)| r),
        }
    }

    fn run_runner(&mut self, idx: usize, _unused: Option<()>) {
        self.step_runner(idx, Slot::Main);
    }

    fn step_runner(&mut self, idx: usize, slot: Slot) {
        let (cmds, mut pc, mut wait_until, mut done) = match self.runner_ref(idx, slot) {
            Some(r) => (r.cmds.clone(), r.pc, r.wait_until, r.done),
            None => return,
        };
        loop {
            if done || wait_until > self.tick {
                break;
            }
            if pc >= cmds.len() {
                done = true;
                break;
            }
            let cmd = cmds[pc].clone();
            if cmd.ignored {
                pc += 1;
                continue;
            }
            *self.exec_counts.entry(cmd.ty).or_insert(0) += 1;
            let flow = self.exec_command(idx, &cmd);
            // If the command replaced this runner (action change on
            // self, disappear, scene load), stop: the new runner
            // governs from the next frame.
            let replaced = match self.runner_ref(idx, slot) {
                Some(r) => !Rc::ptr_eq(&r.cmds, &cmds),
                None => true,
            };
            if replaced {
                return;
            }
            match flow {
                Flow::Next => {
                    pc += 1;
                    if pc >= cmds.len() {
                        done = true;
                        break;
                    }
                }
                Flow::Wait(u) => {
                    pc += 1;
                    wait_until = u;
                    break;
                }
                Flow::Break => {
                    done = true;
                    break;
                }
                Flow::LoopR => {
                    pc = 0;
                    break;
                }
            }
        }
        if let Some(r) = self.runner_mut(idx, slot)
            && Rc::ptr_eq(&r.cmds, &cmds)
        {
            r.pc = pc;
            r.wait_until = wait_until;
            r.done = done;
        }
    }

    // ---- common action programs --------------------------------------

    fn step_common(&mut self, idx: usize) {
        let uid = self.instances[idx].uid;
        let oid = self.instances[idx].object_id;
        let cas_list: Vec<CommonDef> = self.proj.objects[&oid].common.clone();
        for cas in &cas_list {
            // already running?
            let running_pos = self.instances[idx]
                .common_runners
                .iter()
                .position(|(id, _)| *id == cas.id);
            if let Some(pos) = running_pos {
                self.step_runner(idx, Slot::Common(pos));
                let done = self.instances[idx]
                    .common_runners
                    .get(pos)
                    .map(|(_, r)| r.done)
                    .unwrap_or(true);
                if done {
                    self.instances[idx].common_runners.remove(pos);
                }
                continue;
            }
            // link-gated start (link, then link2 as alternative)
            for link in [&cas.link, &cas.link2].into_iter().flatten() {
                if self.link_fires(idx, link, (uid, 1_000_000 + cas.id)) {
                    let cmds = Rc::new(cas.action.commands.clone());
                    self.instances[idx]
                        .common_runners
                        .push((cas.id, Runner::new(cmds, format!("common {}", cas.id))));
                    break;
                }
            }
        }
    }

    // ---- links ---------------------------------------------------------

    /// Evaluate a link's input + condition set for instance `idx`.
    /// `prev_key` keys the edge memory for changeConditionType 1.
    pub fn link_fires(&mut self, idx: usize, link: &LinkDef, prev_key: (u64, i64)) -> bool {
        if link.use_input && !link.inputs.iter().all(|ic| self.eval_input(idx, ic)) {
            return false;
        }
        if link.no_input && (!self.input.keys.is_empty() || self.input.dir != 0) {
            return false;
        }
        let mut acc: Option<bool> = None;
        for cond in &link.conds {
            if cond.ignored {
                continue;
            }
            *self.cond_counts.entry(cond.ty).or_insert(0) += 1;
            let mut v = self.eval_cond(idx, cond);
            if cond.not_flag {
                v = !v;
            }
            acc = Some(match acc {
                None => v,
                Some(a) => {
                    if cond.cond_and {
                        a && v
                    } else {
                        a || v
                    }
                }
            });
        }
        let cur = acc.unwrap_or(true);
        let prev = self.link_prev.get(&prev_key).copied().unwrap_or(false);
        self.link_prev.insert(prev_key, cur);
        match link.change_condition_type {
            // 1: rising edge of the condition set
            1 => cur && !prev,
            // 3: the current action's program has completed and
            // the conditions hold (these links usually carry no
            // conditions at all)
            3 => {
                cur && self.instances[idx]
                    .runner
                    .as_ref()
                    .map(|r| r.done)
                    .unwrap_or(true)
            }
            // 0: level
            _ => cur,
        }
    }

    fn eval_links(&mut self, idx: usize) {
        let uid = self.instances[idx].uid;
        let oid = self.instances[idx].object_id;
        let cur_action = self.instances[idx].action_id;
        let links: Vec<LinkDef> = self.proj.objects[&oid].links.clone();
        let mut cands: Vec<&LinkDef> = links
            .iter()
            .filter(|l| l.from_kind == 0 && l.from_id == cur_action)
            .collect();
        // higher priority value first; stable for equal priorities
        cands.sort_by_key(|l| std::cmp::Reverse(l.priority));
        for link in cands {
            if !self.instances[idx].alive {
                return;
            }
            if self.link_fires(idx, link, (uid, link.id)) {
                match link.to_kind {
                    0 => {
                        let from = self.instances[idx].action_id;
                        self.set_action(idx, link.to_id);
                        if self.instances[idx].action_id != from {
                            self.log_line(format!(
                                "obj {} link {}: action {} -> {}",
                                oid, link.id, from, link.to_id
                            ));
                        }
                        return;
                    }
                    2 => {
                        // start the common program (step_common also
                        // starts these via their own links; here the
                        // action link triggers it directly)
                        let cas = self.proj.objects[&oid]
                            .common
                            .iter()
                            .find(|c| c.id == link.to_id)
                            .cloned();
                        if let Some(cas) = cas {
                            let already = self.instances[idx]
                                .common_runners
                                .iter()
                                .any(|(id, _)| *id == cas.id);
                            if !already {
                                let cmds = Rc::new(cas.action.commands.clone());
                                self.instances[idx].common_runners.push((
                                    cas.id,
                                    Runner::new(cmds, format!("common {}", cas.id)),
                                ));
                            }
                        }
                        return;
                    }
                    _ => return,
                }
            }
        }
    }

    fn eval_input(&self, _idx: usize, ic: &Json) -> bool {
        let mut ok = true;
        if ic.b("useKey", false) {
            let key = ic.i("operationKeyId", -1);
            let trigger = ic.i("triggerType", 0);
            let down = self.input.key_down(key);
            let prev = self.prev_input.key_down(key);
            ok = match trigger {
                0 => down && !prev,
                1 => !down && prev,
                _ => down,
            };
        }
        if ic.i("directionInputType", 0) != 0 {
            let need = ic.i("directionBit", 0);
            if need != 0 && (self.input.dir & need) == 0 {
                ok = false;
            }
        }
        ok
    }

    // ---- conditions ----------------------------------------------------

    pub fn eval_cond(&mut self, idx: usize, cond: &Cond) -> bool {
        let p = cond.payload().cloned().unwrap_or(Json::Null);
        let inst = &self.instances[idx];
        let uid = inst.uid;
        match cond.ty {
            0 => inst.touch.any() || inst.on_ground,
            4 => {
                let tid = p.i("objectId", -1);
                self.instances
                    .iter()
                    .any(|i| i.alive && i.object_id == tid && (i.touch.any() || i.on_ground))
            }
            5 => inst.attacked_this_frame,
            7 => {
                let tid = p.i("objectId", -1);
                let dist = p.f("distance", p.f("range", 100.0));
                let (x, y) = (inst.x, inst.y);
                self.instances.iter().any(|i| {
                    i.alive
                        && i.uid != uid
                        && (tid < 0 || i.object_id == tid)
                        && ((i.x - x).powi(2) + (i.y - y).powi(2)).sqrt() <= dist
                })
            }
            8 => {
                let tid = p.i("objectId", -1);
                let my_face = inst.facing;
                self.instances.iter().any(|i| {
                    i.alive
                        && i.uid != uid
                        && (tid < 0 || i.object_id == tid)
                        && facing_toward(i.x - inst.x, my_face)
                        && facing_toward(inst.x - i.x, i.facing)
                })
            }
            10 => {
                let tid = p.i("objectId", -1);
                let dist = p.f("distance", p.f("range", 200.0));
                let (x, y, f) = (inst.x, inst.y, inst.facing);
                self.instances.iter().any(|i| {
                    i.alive
                        && i.uid != uid
                        && (tid < 0 || i.object_id == tid)
                        && ((i.x - x).powi(2) + (i.y - y).powi(2)).sqrt() <= dist
                        && facing_toward(i.x - x, f)
                })
            }
            11 => {
                let want = p.i("directionBit", p.i("direction", -1));
                want >= 0 && inst.facing == want
            }
            12 => {
                let tid = p.i("objectId", -1);
                if tid < 0 || tid == inst.object_id {
                    inst.hp() <= 0.0
                } else {
                    self.instances
                        .iter()
                        .any(|i| i.alive && i.object_id == tid && i.hp() <= 0.0)
                }
            }
            15 => {
                let prob = p.f("probability", 0.0);
                (self.rng.next() % 10000) as f64 / 100.0 < prob
            }
            16 => {
                let secs = p.f("time", 0.0);
                (self.tick - inst.action_started) as f64 >= secs * 300.0
            }
            17 => self.eval_switch_var_cond(idx, &p),
            18 => inst.anim.finished,
            20 => {
                let aid = p.i("actionId", -1);
                inst.action_started == self.tick && inst.action_id == aid
            }
            22 => {
                let (bx, by, bw, bh) = self.wall_box(idx);
                let scene = self.proj.scenes.iter().find(|s| s.id == self.scene_id);
                match scene {
                    Some(s) => {
                        let (x, y) = (inst.x + bx, inst.y + by);
                        let cx0 = (x / self.proj.tile_w).floor() as i64;
                        let cy0 = (y / self.proj.tile_h).floor() as i64;
                        let cx1 = ((x + bw) / self.proj.tile_w).floor() as i64;
                        let cy1 = ((y + bh) / self.proj.tile_h).floor() as i64;
                        let mut buried = false;
                        for cx in cx0..=cx1 {
                            for cy in cy0..=cy1 {
                                if s.walls.contains_key(&(cx, cy)) {
                                    buried = true;
                                }
                            }
                        }
                        buried
                    }
                    None => false,
                }
            }
            25 => {
                inst.hit_this_frame
                    || (self.tick - inst.last_hit_tick) <= self.step300() && inst.last_hit_tick > 0
            }
            t if t >= 1000 => crate::plugins::eval_condition(self, idx, cond),
            _ => false,
        }
    }

    fn eval_switch_var_cond(&mut self, idx: usize, p: &Json) -> bool {
        let uid = self.instances[idx].uid;
        if p.b("swtch", false) {
            let oref = p.i("switchObjectId", REF_SELF);
            let qual = p.i("switchQualifierId", QUAL_SINGLE);
            let sid = p.i("switchId", -1);
            let cur = self.get_switch_scoped(uid, oref, qual, sid);
            match p.i("switchCondition", 0) {
                0 => cur,
                1 => !cur,
                2 => {
                    let prev = self.get_switch_scoped_prev(uid, oref, qual, sid);
                    !prev && cur
                }
                3 => {
                    let prev = self.get_switch_scoped_prev(uid, oref, qual, sid);
                    prev && !cur
                }
                _ => cur,
            }
        } else {
            let oref = p.i("variableObjectId", REF_SELF);
            let qual = p.i("variableQualifierId", QUAL_SINGLE);
            let vid = p.i("variableId", -1);
            let lhs = self.get_var_scoped(uid, oref, qual, vid);
            let rhs = match p.i("compareValueType", 0) {
                1 => self.get_var_scoped(
                    uid,
                    p.i("compareVariableObjectId", REF_SELF),
                    p.i("compareVariableQualifierId", QUAL_SINGLE),
                    p.i("compareVariableId", -1),
                ),
                2 => f64::NAN,
                _ => p.f("compareValue", 0.0),
            };
            compare(lhs, p.i("compareVariableOperator", 2), rhs)
        }
    }

    // ---- commands ------------------------------------------------------

    pub fn exec_command(&mut self, idx: usize, cmd: &Cmd) -> Flow {
        let p = cmd.payload().cloned().unwrap_or(Json::Null);
        let uid = self.instances[idx].uid;
        match cmd.ty {
            0 => self.cmd_template_move(idx, &p),
            1 => self.cmd_object_lock(idx, &p),
            2 => self.cmd_object_create(idx, &p),
            4 => self.cmd_object_move(idx, &p),
            5 => self.cmd_push_pull(idx, &p),
            7 => {
                self.log_line(format!(
                    "layerMove layer {} -> ({},{})",
                    p.i("layerId", -1),
                    p.f("x", 0.0),
                    p.f("y", 0.0)
                ));
                Flow::Next
            }
            9 => self.cmd_bullet_fire(idx, &p),
            10 => {
                self.instances[idx].alive = false;
                self.log_line(format!("disappear obj {}", self.instances[idx].object_id));
                Flow::Break
            }
            12 => {
                let tid = p.i("objectId", REF_SELF);
                let targets = self.resolve(uid, if tid == -1 { REF_SELF } else { tid }, QUAL_WHOLE);
                for t in targets {
                    self.instances[t].switches.insert(SW_DISABLED, true);
                }
                Flow::Next
            }
            17 | 18 | 19 | 20 | 28 | 44 => {
                self.log_line(format!(
                    "scene/object effect cmd {} {}",
                    cmd.ty,
                    crate::json::stringify(&p)
                ));
                Flow::Next
            }
            53 => {
                self.log_line("menuHide".into());
                Flow::Next
            }
            25 => self.cmd_sound(idx, &p, cmd.ty),
            26 | 27 => {
                let text = self.text_of(&p);
                self.log_line(format!(
                    "{} text {} '{}'",
                    if cmd.ty == 26 { "message" } else { "scroll" },
                    p.i("textId", -1),
                    text.chars().take(60).collect::<String>()
                ));
                Flow::Next
            }
            30 => {
                let id = p.i("imageId", -1);
                let name = self.proj.image_names.get(&id).cloned().unwrap_or_default();
                self.log_line(format!("imageShow {id} '{name}'"));
                Flow::Next
            }
            31 => self.cmd_switch_var_change(idx, &p),
            32 => self.cmd_reset(idx, &p),
            33 => {
                self.game_speed = p.f("gameSpeed", 100.0);
                self.log_line(format!("gameSpeed {}", self.game_speed));
                Flow::Next
            }
            34 => Flow::Wait(self.tick + p.i("duration300", 0)),
            35 => {
                // sceneTerminate: end the current scene; the frame
                // loop loads the transition-flow successor at frame
                // end (pending_scene). Only the termination-only
                // successor is followed (Project::flow_next); any
                // other termination is refused by name in the log.
                match self.proj.flow_next.get(&self.scene_id).copied() {
                    Some(next) => {
                        self.pending_scene = Some(next);
                        self.log_line(format!("sceneTerminate scene {} -> {next}", self.scene_id));
                    }
                    None => {
                        self.log_line(format!(
                            "sceneTerminate scene {} refused: no termination-only flow successor",
                            self.scene_id
                        ));
                    }
                }
                Flow::Break
            }
            38 => self.cmd_direction_move(idx, &p),
            40 => {
                let tid = p.i("objectId", REF_SELF);
                let qual = p.i("qualifierId", QUAL_SINGLE);
                let aid = p.i("actionId", -1);
                let targets = self.resolve(uid, if tid == -1 { REF_SELF } else { tid }, qual);
                for t in targets {
                    self.set_action(t, aid);
                }
                Flow::Next
            }
            41 => {
                self.log_line(format!("particleShow {}", p.i("particleId", -1)));
                Flow::Next
            }
            42 => self.cmd_timer(idx, &p),
            43 => {
                self.log_line("sceneShake".into());
                Flow::Next
            }
            45 => {
                self.log_line(format!("particleRemove {}", p.i("particleId", -1)));
                Flow::Next
            }
            46 | 47 => {
                let lid = p.i("layerId", -1);
                if cmd.ty == 46 {
                    if !self.plugins.hidden_layers.contains(&lid) {
                        self.plugins.hidden_layers.push(lid);
                    }
                } else {
                    self.plugins.hidden_layers.retain(|x| *x != lid);
                }
                self.log_line(format!(
                    "{} layer {}",
                    if cmd.ty == 46 {
                        "layerHide"
                    } else {
                        "layerShow"
                    },
                    lid
                ));
                Flow::Next
            }
            50 => {
                let script = p.s("script");
                crate::plugins::exec_script(self, idx, &script)
            }
            51 => {
                self.log_line(format!("soundStop type {}", p.i("soundType", -1)));
                if p.i("soundType", -1) == 2 {
                    self.current_bgm = None;
                }
                Flow::Next
            }
            52 => {
                self.log_line(format!("menuShow layer {}", p.i("layerId", -1)));
                Flow::Next
            }
            54 => {
                let bit = p.i("directionBit", p.i("displayDirection", -1));
                if bit > 0 {
                    self.instances[idx].facing = bit;
                }
                Flow::Next
            }
            55 => self.cmd_load_file(idx, &p),
            57 => {
                self.instances[idx].lock_target = None;
                Flow::Next
            }
            58 => {
                self.log_line(format!("resourceSetChange {}", crate::json::stringify(&p)));
                Flow::Next
            }
            t if t >= 1000 => crate::plugins::exec_command(self, idx, cmd),
            t => {
                self.log_line(format!("unimplemented command {t}"));
                Flow::Next
            }
        }
    }

    fn text_of(&self, p: &Json) -> String {
        let tid = p.i("textId", -1);
        if tid < 0 {
            return String::new();
        }
        match self.proj.texts.get(&tid) {
            Some((_, locales)) => {
                let loc = &self.proj.initial_locale;
                locales
                    .iter()
                    .find(|(l, _)| l == loc)
                    .or_else(|| locales.iter().find(|(l, _)| l == "en_US"))
                    .or_else(|| locales.first())
                    .map(|(_, s)| s.clone())
                    .unwrap_or_default()
            }
            None => String::new(),
        }
    }

    fn cmd_sound(&mut self, _idx: usize, p: &Json, _ty: i64) -> Flow {
        let kind = p.i("soundType", p.i("type", 0));
        let (id, names) = match kind {
            1 => (p.i("voiceId", p.i("id", -1)), &self.proj.se_names),
            2 => (p.i("bgmId", p.i("id", -1)), &self.proj.bgm_names),
            _ => (p.i("seId", p.i("id", -1)), &self.proj.se_names),
        };
        let name = names.get(&id).cloned().unwrap_or_default();
        if kind == 2 {
            self.current_bgm = Some(id);
        }
        self.log_line(format!(
            "sound kind {} id {} '{}' vol {}",
            kind,
            id,
            name,
            p.i("volume", 100)
        ));
        Flow::Next
    }

    fn cmd_template_move(&mut self, idx: usize, p: &Json) -> Flow {
        let kind = p.i("moveType", 6);
        let (snap_facing, snap_x, snap_y, snap_uid, snap_oid) = {
            let inst = &self.instances[idx];
            (inst.facing, inst.x, inst.y, inst.uid, inst.object_id)
        };
        let o = &self.proj.objects[&snap_oid];
        let (h_move, v_move) = (o.h_move, o.v_move);
        let facing_sign = if snap_facing == DIR_LEFT { -1.0 } else { 1.0 };
        let mut dur = 0i64;
        let mut infinite = false;
        if let Some(kv) = p.as_obj() {
            for (k, v) in kv {
                if k.ends_with("Duration300") {
                    dur = dur.max(v.as_i64().unwrap_or(0));
                }
                if k.ends_with("Infinite") && v.as_bool().unwrap_or(false) {
                    infinite = true;
                }
            }
        }
        let until = if infinite || dur <= 0 {
            i64::MAX / 2
        } else {
            self.tick + dur
        };
        let (vx, vy) = match kind {
            0 => (facing_sign * h_move, 0.0),
            1 => (0.0, -v_move),
            2 => (facing_sign * h_move, 0.0),
            3 => {
                let a = (self.rng.next() % 360) as f64 * std::f64::consts::PI / 180.0;
                (a.cos() * h_move, a.sin() * h_move)
            }
            6 => (0.0, 0.0),
            _ => (0.0, 0.0),
        };
        // target for near/apart kinds: nearest instance of the
        // payload's group (defensive key scan), else nearest other.
        let target_uid = if kind == 4 || kind == 5 {
            let mut group: i64 = -1;
            if let Some(kv) = p.as_obj() {
                for (k, v) in kv {
                    if k.contains("Group")
                        && let Some(g) = v.as_i64()
                    {
                        group = g;
                    }
                }
            }
            let (x, y) = (snap_x, snap_y);
            self.instances
                .iter()
                .filter(|i| {
                    i.alive
                        && i.uid != snap_uid
                        && (group < 0 || self.proj.objects[&i.object_id].group == group)
                })
                .min_by(|a, b| {
                    let da = (a.x - x).powi(2) + (a.y - y).powi(2);
                    let db = (b.x - x).powi(2) + (b.y - y).powi(2);
                    da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|i| i.uid)
        } else {
            None
        };
        let inst = &mut self.instances[idx];
        if kind == 6 {
            inst.vx = 0.0;
            inst.move_mode = MoveMode::None;
        } else {
            inst.move_mode = MoveMode::Timed {
                kind,
                until,
                vx,
                vy,
                target_uid,
            };
        }
        Flow::Next
    }

    fn cmd_object_lock(&mut self, idx: usize, p: &Json) -> Flow {
        let (x, y) = (self.instances[idx].x, self.instances[idx].y);
        let oid = p.i("objectId", -1);
        let group = p.i("objectGroup", -2);
        let mut best: Option<(u64, f64)> = None;
        for i in &self.instances {
            if !i.alive || i.uid == self.instances[idx].uid {
                continue;
            }
            if oid > 0 && i.object_id != oid {
                continue;
            }
            if group >= -1 && group != -2 && self.proj.objects[&i.object_id].group != group {
                continue;
            }
            let d = (i.x - x).powi(2) + (i.y - y).powi(2);
            if best.map(|(_, bd)| d < bd).unwrap_or(true) {
                best = Some((i.uid, d));
            }
        }
        self.instances[idx].lock_target = best.map(|(u, _)| u);
        Flow::Next
    }

    fn cmd_object_create(&mut self, idx: usize, p: &Json) -> Flow {
        let prob = p.f("probability", 100.0);
        if prob < 100.0 && (self.rng.next() % 10000) as f64 / 100.0 >= prob {
            return Flow::Next;
        }
        let oid = p.i("objectId", -1);
        if oid < 0 {
            return Flow::Next;
        }
        let (sx, sy) = (self.instances[idx].x, self.instances[idx].y);
        let x = sx + p.f("adjustX", 0.0);
        let y = sy + p.f("adjustY", 0.0);
        let aid = p.i("actionId", -1);
        let parent = if p.b("childObject", false) {
            Some(self.instances[idx].uid)
        } else {
            None
        };
        let uid = self.spawn_object(oid, x, y, aid, parent);
        if let Some(u) = uid {
            self.log_line(format!(
                "objectCreate {} at ({:.0},{:.0}) uid {}",
                oid, x, y, u
            ));
        }
        Flow::Next
    }

    fn cmd_object_move(&mut self, idx: usize, p: &Json) -> Flow {
        let dur = p.i("moveDuration300", 300).max(1);
        let move_type = p.i("moveType", 0);
        let (sx, sy) = (self.instances[idx].x, self.instances[idx].y);
        let (tx, ty) = if move_type == 1 || p.get("posX").is_some() && move_type != 0 {
            (p.f("posX", sx), p.f("posY", sy))
        } else {
            let ang = p.f("angle", 0.0) * std::f64::consts::PI / 180.0;
            let dist = p.f("moveDistance", 0.0);
            (sx + ang.cos() * dist, sy + ang.sin() * dist)
        };
        let frames = dur as f64 / 5.0;
        let vx = (tx - sx) / frames;
        let vy = (ty - sy) / frames;
        self.instances[idx].move_mode = MoveMode::Timed {
            kind: 0,
            until: self.tick + dur,
            vx,
            vy,
            target_uid: None,
        };
        Flow::Next
    }

    fn cmd_push_pull(&mut self, idx: usize, p: &Json) -> Flow {
        let pull = p.i("type", p.i("pushPullType", 0)) == 1;
        let power = p.f("power", p.f("distance", 2.0));
        let (sx, sy) = (self.instances[idx].x, self.instances[idx].y);
        let uid = self.instances[idx].uid;
        for i in &mut self.instances {
            if !i.alive || i.uid == uid {
                continue;
            }
            let dx = i.x - sx;
            let dy = i.y - sy;
            let d = (dx * dx + dy * dy).sqrt();
            if d > 0.0 && d <= 120.0 {
                let s = if pull { -power } else { power };
                i.vx += dx / d * s;
                i.vy += dy / d * s;
            }
        }
        Flow::Next
    }

    fn cmd_bullet_fire(&mut self, idx: usize, p: &Json) -> Flow {
        let oid = self.instances[idx].object_id;
        let o = &self.proj.objects[&oid];
        let sid = p.i("fireBulletSettingId", 0);
        let setting = o.fire_bullet_settings.get(sid as usize).cloned();
        let bullet_obj = setting
            .as_ref()
            .map(|s| s.i("objectId", -1))
            .unwrap_or_else(|| p.i("objectId", -1));
        if bullet_obj < 0 {
            self.log_line("bulletFire: no bullet object".into());
            return Flow::Next;
        }
        let (sx, sy) = (self.instances[idx].x, self.instances[idx].y);
        let speed = setting
            .as_ref()
            .map(|s| s.f("moveSpeed", s.f("speed", 3.0)))
            .unwrap_or(3.0);
        let facing = self.instances[idx].facing;
        let parent = self.instances[idx].uid;
        let aid = setting.as_ref().map(|s| s.i("actionId", -1)).unwrap_or(-1);
        if let Some(buid) = self.spawn_object(bullet_obj, sx, sy, aid, Some(parent)) {
            if let Some(b) = self.instances.iter_mut().find(|i| i.uid == buid) {
                let vx = if facing == DIR_LEFT { -speed } else { speed };
                b.facing = facing;
                b.move_mode = MoveMode::Timed {
                    kind: 0,
                    until: i64::MAX / 2,
                    vx,
                    vy: 0.0,
                    target_uid: None,
                };
            }
            self.log_line(format!("bulletFire {} uid {}", bullet_obj, buid));
        }
        Flow::Next
    }

    fn cmd_switch_var_change(&mut self, idx: usize, p: &Json) -> Flow {
        let uid = self.instances[idx].uid;
        if p.b("swtch", false) {
            let oref = p.i("switchObjectId", REF_SELF);
            let qual = p.i("switchQualifierId", QUAL_SINGLE);
            let sid = p.i("switchId", -1);
            let op = p.i("switchValue", 0);
            if oref == REF_COMMON {
                let cur = self.get_switch_scoped(uid, oref, qual, sid);
                let v = match op {
                    0 => true,
                    1 => false,
                    _ => !cur,
                };
                self.set_switch_scoped(uid, oref, qual, sid, v);
            } else {
                let targets = self.resolve(uid, oref, qual);
                for t in targets {
                    let cur = self.instances[t].get_switch(self.proj, sid);
                    let v = match op {
                        0 => true,
                        1 => false,
                        _ => !cur,
                    };
                    self.instances[t].switches.insert(sid, v);
                }
            }
        } else {
            let oref = p.i("variableObjectId", REF_SELF);
            let qual = p.i("variableQualifierId", QUAL_SINGLE);
            let vid = p.i("variableId", -1);
            if vid < 0 {
                return Flow::Next;
            }
            let op = p.i("variableAssignOperator", 0);
            let value = match p.i("variableAssignValueType", 0) {
                1 => self.get_var_scoped(
                    uid,
                    p.i("assignVariableObjectId", REF_SELF),
                    p.i("assignVariableQualifierId", QUAL_SINGLE),
                    p.i("assignVariableId", -1),
                ),
                2 => {
                    let mn = p.i("randomMin", 0);
                    let mx = p.i("randomMax", 100);
                    if mx > mn {
                        mn as f64 + (self.rng.next() % ((mx - mn + 1) as u64)) as f64
                    } else {
                        mn as f64
                    }
                }
                3 => {
                    let script = p.s("assignScript");
                    if !script.is_empty() {
                        self.log_line(format!(
                            "assignScript: {}",
                            script.chars().take(80).collect::<String>()
                        ));
                    }
                    p.f("assignValue", 0.0)
                }
                _ => p.f("assignValue", 0.0),
            };
            if oref == REF_COMMON {
                let cur = self.get_var_scoped(uid, oref, qual, vid);
                if let Some(nv) = apply_op(cur, op, value) {
                    self.set_var_scoped(uid, oref, qual, vid, nv);
                }
            } else {
                let targets = self.resolve(uid, oref, qual);
                for t in targets {
                    let cur = self.instances[t].get_var(self.proj, vid);
                    if let Some(nv) = apply_op(cur, op, value) {
                        let inst = &mut self.instances[t];
                        match vid {
                            VAR_X => inst.x = nv,
                            VAR_Y => inst.y = nv,
                            VAR_VX => inst.vx = nv,
                            VAR_VY => inst.vy = nv,
                            _ => {
                                inst.vars.insert(vid, nv);
                            }
                        }
                    }
                }
            }
        }
        Flow::Next
    }

    fn cmd_reset(&mut self, idx: usize, p: &Json) -> Flow {
        let uid = self.instances[idx].uid;
        // reset project-common stores when the payload targets them,
        // else reset the executing instance's stores.
        if p.i("switchObjectId", REF_COMMON) == REF_COMMON
            && p.i("variableObjectId", REF_COMMON) == REF_COMMON
        {
            self.g_switches = self
                .proj
                .switches
                .iter()
                .map(|d| (d.id, d.initial))
                .collect();
            self.g_vars = self
                .proj
                .variables
                .iter()
                .map(|d| (d.id, d.initial))
                .collect();
        } else {
            let inst = &mut self.instances[idx];
            inst.switches.clear();
            let o = &self.proj.objects[&inst.object_id];
            let hp = o.hp;
            let max_hp = o.max_hp;
            inst.vars.clear();
            inst.vars.insert(VAR_HP, hp);
            inst.vars.insert(VAR_MAX_HP, max_hp);
            inst.vars.insert(VAR_DAMAGE_RATIO, 100.0);
        }
        let _ = uid;
        Flow::Next
    }

    fn cmd_direction_move(&mut self, idx: usize, p: &Json) -> Flow {
        let bit = p.i("directionBit", -1);
        let inst = &mut self.instances[idx];
        if bit > 0 {
            inst.facing = bit;
        }
        let o = &self.proj.objects[&inst.object_id];
        let h = o.h_move;
        let facing = inst.facing;
        let (vx, vy) = match facing {
            DIR_LEFT => (-h, 0.0),
            DIR_RIGHT => (h, 0.0),
            DIR_TOP => (0.0, -h),
            DIR_BOTTOM => (0.0, h),
            _ => (0.0, 0.0),
        };
        let dur = p.i("duration300", 30);
        inst.move_mode = MoveMode::Timed {
            kind: 0,
            until: self.tick + dur,
            vx,
            vy,
            target_uid: None,
        };
        Flow::Next
    }

    fn cmd_timer(&mut self, idx: usize, p: &Json) -> Flow {
        let uid = self.instances[idx].uid;
        let var_id = p.i("timerVariableId", -1);
        if p.b("start", false) {
            self.timers
                .retain(|t| !(t.owner_uid == uid && t.var_id == var_id));
            self.timers.push(Timer {
                owner_uid: uid,
                obj_ref: p.i("timerVariableObjectId", REF_COMMON),
                qualifier: p.i("timerVariableQualifierId", QUAL_SINGLE),
                var_id,
                start_tick: self.tick,
                count_up: p.b("countUp", true),
                second_type: p.i("secondType", 1),
                second300: p.i("second300", 300),
                running: true,
            });
        } else {
            for t in &mut self.timers {
                if t.owner_uid == uid && t.var_id == var_id {
                    t.running = false;
                }
            }
        }
        Flow::Next
    }

    fn cmd_load_file(&mut self, _idx: usize, p: &Json) -> Flow {
        match self.save_data.clone() {
            Some(save) => {
                if p.b("projectCommonSwitches", false)
                    && let Some(Json::Obj(kv)) = save.get("projectCommonSwitches")
                {
                    for (k, v) in kv {
                        if let (Ok(id), Some(b)) = (k.parse::<i64>(), v.as_bool()) {
                            self.g_switches.insert(id, b);
                        }
                    }
                }
                if p.b("projectCommonVariables", false)
                    && let Some(Json::Obj(kv)) = save.get("projectCommonVariables")
                {
                    for (k, v) in kv {
                        if let (Ok(id), Some(n)) = (k.parse::<i64>(), v.as_f64()) {
                            self.g_vars.insert(id, n);
                        }
                    }
                }
                if p.b("sceneAtTimeOfSave", false)
                    && let Some(sid) = save
                        .get("sceneData")
                        .and_then(|s| s.get("sceneId"))
                        .and_then(|v| v.as_i64())
                {
                    self.pending_scene = Some(sid);
                }
                self.log_line("loadFile: save data applied".into());
            }
            None => {
                self.log_line("loadFile: no save data present".into());
            }
        }
        Flow::Next
    }
}

pub fn compare(lhs: f64, op: i64, rhs: f64) -> bool {
    match op {
        0 => lhs < rhs,
        1 => lhs <= rhs,
        2 => lhs == rhs,
        3 => lhs >= rhs,
        4 => lhs > rhs,
        5 => lhs != rhs,
        _ => lhs == rhs,
    }
}

pub fn apply_op(cur: f64, op: i64, value: f64) -> Option<f64> {
    match op {
        0 => Some(value),
        1 => Some(cur + value),
        2 => Some(cur - value),
        3 => Some(cur * value),
        4 => {
            if value == 0.0 {
                None
            } else {
                Some(cur / value)
            }
        }
        5 => {
            if value == 0.0 {
                None
            } else {
                Some(cur % value)
            }
        }
        _ => Some(value),
    }
}

pub fn facing_toward(dx: f64, facing: i64) -> bool {
    match facing {
        DIR_LEFT => dx < 0.0,
        DIR_RIGHT => dx > 0.0,
        _ => true,
    }
}
