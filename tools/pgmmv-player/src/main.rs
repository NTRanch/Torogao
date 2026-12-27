//! PGMMV project player — clean-room, estate-authored (G-T4,
//! 2026-12-27).
//!
//! Loads a Pixel Game Maker MV `project.json` (the format of
//! record: folder-nested identity lists `sceneList` / `objectList`
//! / `animationList`, per-object `actionList` of `objCommandList`
//! command lists, an object-level `actionLinkList` whose entries
//! carry a single-key `linkCondition`, `variableList` /
//! `switchList` initial values as the game's shipped tuning) and
//! plays it headlessly: a census mode that reports the same
//! structural facts fathom's PGMMV census reports, and a fixed-step
//! (60 steps/s) two-fighter runtime driven by a verb script, with
//! save/load and a deterministic transcript.
//!
//! Format knowledge crosses from fathom's census module
//! (`crates/fathom-native/src/pgmmv.rs`) and the Baragon worked
//! title's closure of record; all code here is written fresh in
//! torogao's tree. Command and condition payloads follow the
//! player's pack contract (README): every command or condition the
//! runtime does not implement is counted by name in the run stats,
//! never silently dropped.

mod json;
use json::Value;
use std::collections::BTreeMap;

// ---------- project model ----------

#[derive(Clone, Default, Debug)]
pub struct Cmd {
    name: String,
    payload: Value,
    children: Vec<Cmd>,
}

#[derive(Clone, Default, Debug)]
pub struct Action {
    name: String,
    cmds: Vec<Cmd>,
}

#[derive(Clone, Default, Debug)]
pub struct Link {
    from: usize,
    to: usize,
    cond_name: String,
    cond: Value,
}

#[derive(Clone, Default, Debug)]
pub struct ObjDef {
    id: i64,
    name: String,
    actions: Vec<Action>,
    links: Vec<Link>,
    /// Damage of the first attackChange found in the def, used when
    /// an instance of this object is spawned as a projectile.
    projectile_damage: i64,
}

#[derive(Default, Debug)]
pub struct Facts {
    leaf_scenes: usize,
    leaf_objects: usize,
    leaf_animations: usize,
    leaf_texts: usize,
    scene_parts: usize,
    actions: usize,
    links: usize,
    commands: u64,
    command_vocab: BTreeMap<String, u64>,
    condition_vocab: BTreeMap<String, u64>,
}

#[derive(Default, Debug)]
pub struct Project {
    objects: Vec<ObjDef>,
    vars_init: BTreeMap<i64, i64>,
    switches_init: BTreeMap<i64, bool>,
    facts: Facts,
}

/// Expand a folder-nested list to its leaves: an entry with
/// `folder: true` and a `children` array contributes its children,
/// recursively; every other entry is a leaf. (The census's rule.)
fn leaves(list: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    if let Some(items) = list.as_arr_opt() {
        for item in items {
            if item.get("folder").map(|v| v.as_bool()) == Some(true) {
                if let Some(children) = item.get("children") {
                    out.extend(leaves(children));
                    continue;
                }
            }
            out.push(item.clone());
        }
    }
    out
}

fn cmds_of(list: &Value) -> Vec<Cmd> {
    let mut out = Vec::new();
    if let Some(items) = list.as_arr_opt() {
        for item in items {
            if let Some(obj) = item.as_obj() {
                for (key, payload) in obj {
                    if key == "children" {
                        continue;
                    }
                    let children = item.get("children").map(cmds_of).unwrap_or_default();
                    out.push(Cmd {
                        name: key.clone(),
                        payload: payload.clone(),
                        children,
                    });
                }
            }
        }
    }
    out
}

fn count_commands(cmds: &[Cmd], facts: &mut Facts) {
    for c in cmds {
        *facts.command_vocab.entry(c.name.clone()).or_insert(0) += 1;
        facts.commands += 1;
        count_commands(&c.children, facts);
    }
}

impl Project {
    /// Load and census a project document. Fail-closed by name on
    /// a non-JSON payload, a non-object root, or a missing identity
    /// list — fathom's refusal posture.
    pub fn load(text: &str) -> Result<Project, String> {
        let doc = json::parse(text).map_err(|e| format!("not a JSON document: {e}"))?;
        let root = doc
            .as_obj()
            .ok_or_else(|| "project root is not a JSON object".to_string())?;
        for key in ["sceneList", "objectList", "animationList"] {
            if root.get(key).and_then(|v| v.as_arr_opt()).is_none() {
                return Err(format!(
                    "not a PGMMV project: identity list {key} missing or not an array"
                ));
            }
        }
        let mut proj = Project::default();
        let scenes = leaves(doc.get("sceneList").unwrap_or(&Value::Null));
        let objects = leaves(doc.get("objectList").unwrap_or(&Value::Null));
        let animations = leaves(doc.get("animationList").unwrap_or(&Value::Null));
        let texts = doc.get("textList").map(|t| leaves(t)).unwrap_or_default();
        proj.facts.leaf_scenes = scenes.len();
        proj.facts.leaf_objects = objects.len();
        proj.facts.leaf_animations = animations.len();
        proj.facts.leaf_texts = texts.len();
        for scene in &scenes {
            if let Some(parts) = scene.get("partList").and_then(|v| v.as_arr_opt()) {
                proj.facts.scene_parts += parts.len();
                for part in parts {
                    count_part(part, &mut proj.facts);
                }
            }
        }
        for obj in &objects {
            let mut def = ObjDef {
                id: obj.get("id").map(|v| v.as_i64()).unwrap_or(0),
                name: obj
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                ..Default::default()
            };
            if let Some(items) = obj.get("actionList").and_then(|v| v.as_arr_opt()) {
                for action in items {
                    let cmds = action
                        .get("objCommandList")
                        .map(cmds_of)
                        .unwrap_or_default();
                    count_commands(&cmds, &mut proj.facts);
                    proj.facts.actions += 1;
                    def.actions.push(Action {
                        name: action
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        cmds,
                    });
                }
            }
            if let Some(items) = obj
                .get("commonActionSettingList")
                .and_then(|v| v.as_arr_opt())
            {
                for entry in items {
                    let cmds = entry.get("objCommandList").map(cmds_of).unwrap_or_default();
                    count_commands(&cmds, &mut proj.facts);
                    // Census parity with fathom: common settings
                    // count their commands but are not actions.
                    def.actions.push(Action {
                        name: String::new(),
                        cmds,
                    });
                }
            }
            if let Some(items) = obj.get("actionLinkList").and_then(|v| v.as_arr_opt()) {
                for link in items {
                    proj.facts.links += 1;
                    let (cond_name, cond) = match link.get("linkCondition").and_then(|c| c.as_obj())
                    {
                        Some(map) if map.len() == 1 => {
                            let (k, v) = map.iter().next().unwrap();
                            (k.clone(), v.clone())
                        }
                        _ => (String::new(), Value::Null),
                    };
                    if !cond_name.is_empty() {
                        *proj
                            .facts
                            .condition_vocab
                            .entry(cond_name.clone())
                            .or_insert(0) += 1;
                    }
                    def.links.push(Link {
                        from: link.get("fromAction").map(|v| v.as_i64()).unwrap_or(0) as usize,
                        to: link.get("toAction").map(|v| v.as_i64()).unwrap_or(0) as usize,
                        cond_name,
                        cond,
                    });
                }
            }
            // Projectile damage: the def's first attackChange value.
            'scan: for action in &def.actions {
                for cmd in &action.cmds {
                    if cmd.name == "attackChange" {
                        def.projectile_damage =
                            cmd.payload.get("value").map(|v| v.as_i64()).unwrap_or(0);
                        break 'scan;
                    }
                }
            }
            proj.objects.push(def);
        }
        for var in leaves(doc.get("variableList").unwrap_or(&Value::Null)) {
            let id = var.get("id").map(|v| v.as_i64()).unwrap_or(0);
            let value = ["value", "initialValue", "initial"]
                .iter()
                .find_map(|k| var.get(k))
                .map(|v| v.as_i64())
                .unwrap_or(0);
            proj.vars_init.insert(id, value);
        }
        for sw in leaves(doc.get("switchList").unwrap_or(&Value::Null)) {
            let id = sw.get("id").map(|v| v.as_i64()).unwrap_or(0);
            let value = ["value", "initialValue", "initial"]
                .iter()
                .find_map(|k| sw.get(k))
                .map(|v| v.as_bool())
                .unwrap_or(false);
            proj.switches_init.insert(id, value);
        }
        Ok(proj)
    }

    pub fn object(&self, id: i64) -> Option<&ObjDef> {
        self.objects.iter().find(|o| o.id == id)
    }

    pub fn census_lines(&self) -> Vec<String> {
        let f = &self.facts;
        let mut out = vec![
            format!("leaf_scenes={}", f.leaf_scenes),
            format!("leaf_objects={}", f.leaf_objects),
            format!("leaf_animations={}", f.leaf_animations),
            format!("leaf_texts={}", f.leaf_texts),
            format!("scene_parts={}", f.scene_parts),
            format!("actions={}", f.actions),
            format!("links={}", f.links),
            format!("commands={}", f.commands),
        ];
        for (k, v) in &f.command_vocab {
            out.push(format!("command {k}={v}"));
        }
        for (k, v) in &f.condition_vocab {
            out.push(format!("condition {k}={v}"));
        }
        out
    }
}

fn count_part(part: &Value, facts: &mut Facts) {
    if let Some(items) = part.get("actionList").and_then(|v| v.as_arr_opt()) {
        for action in items {
            let cmds = action
                .get("objCommandList")
                .map(cmds_of)
                .unwrap_or_default();
            count_commands(&cmds, facts);
            facts.actions += 1;
        }
    }
    if let Some(items) = part.get("actionLinkList").and_then(|v| v.as_arr_opt()) {
        for link in items {
            facts.links += 1;
            if let Some(map) = link.get("linkCondition").and_then(|c| c.as_obj())
                && map.len() == 1
            {
                let (k, _) = map.iter().next().unwrap();
                *facts.condition_vocab.entry(k.clone()).or_insert(0) += 1;
            }
        }
    }
}

// ---------- fight runtime ----------

#[derive(Clone, Copy, Default)]
pub struct Attack {
    damage: i64,
    range: i64,
}

#[derive(Clone)]
pub struct Fighter {
    def: usize,
    action: usize,
    clock: u64,
    x: i64,
    y: i64,
    vy: i64,
    attack: Option<Attack>,
    hit_done: bool,
}

#[derive(Clone)]
struct Projectile {
    def: usize,
    x: i64,
    vx: i64,
    target_b: bool, // true: flies at fighter B, false: at A
    damage: i64,
    life: u64,
}

#[derive(Default, Clone)]
pub struct FightStats {
    steps: u64,
    commands_run: u64,
    hits: u64,
    guarded: u64,
    kos: u64,
    counted_commands: BTreeMap<String, u64>,
    counted_conditions: BTreeMap<String, u64>,
}

pub struct Fight {
    proj: Project,
    vars: BTreeMap<i64, i64>,
    switches: BTreeMap<i64, bool>,
    a: Fighter,
    b: Fighter,
    hp_a: i64,
    hp_b: i64,
    projectiles: Vec<Projectile>,
    over: bool,
    pub stats: FightStats,
    pub log: Vec<String>,
}

const STAGE_MIN: i64 = 0;
const STAGE_MAX: i64 = 960;
const WALK: i64 = 2;
const JUMP_VY: i64 = 8;

impl Fight {
    pub fn new(
        proj: Project,
        obj_a: i64,
        hp_a: i64,
        obj_b: i64,
        hp_b: i64,
    ) -> Result<Fight, String> {
        let ia = proj
            .objects
            .iter()
            .position(|o| o.id == obj_a)
            .ok_or_else(|| format!("object {obj_a} not in project"))?;
        let ib = proj
            .objects
            .iter()
            .position(|o| o.id == obj_b)
            .ok_or_else(|| format!("object {obj_b} not in project"))?;
        Ok(Fight {
            vars: proj.vars_init.clone(),
            switches: proj.switches_init.clone(),
            a: Fighter {
                def: ia,
                action: 0,
                clock: 0,
                x: 200,
                y: 0,
                vy: 0,
                attack: None,
                hit_done: false,
            },
            b: Fighter {
                def: ib,
                action: 0,
                clock: 0,
                x: 600,
                y: 0,
                vy: 0,
                attack: None,
                hit_done: false,
            },
            hp_a,
            hp_b,
            projectiles: Vec::new(),
            over: false,
            stats: FightStats::default(),
            log: Vec::new(),
            proj,
        })
    }

    fn var(&self, id: i64) -> i64 {
        self.vars.get(&id).copied().unwrap_or(0)
    }
    fn sw(&self, id: i64) -> bool {
        self.switches.get(&id).copied().unwrap_or(false)
    }
    pub fn hp(&self, b_side: bool) -> i64 {
        self.var(if b_side { self.hp_b } else { self.hp_a })
    }
    pub fn action_of(&self, b_side: bool) -> usize {
        if b_side { self.b.action } else { self.a.action }
    }
    pub fn x_of(&self, b_side: bool) -> i64 {
        if b_side { self.b.x } else { self.a.x }
    }

    fn cond_holds(
        &mut self,
        f: &Fighter,
        cond_name: &str,
        cond: &Value,
        inputs: &[String],
        hp_var: i64,
    ) -> bool {
        let gi = |k: &str| cond.get(k).map(|v| v.as_i64()).unwrap_or(0);
        match cond_name {
            "waitTime" => {
                let frames = ["frames", "time", "value"]
                    .iter()
                    .find_map(|k| cond.get(k))
                    .map(|v| v.as_i64())
                    .unwrap_or(0);
                f.clock >= frames as u64
            }
            "hpZero" => self.var(hp_var) <= 0,
            "switchOn" => self.sw(gi("switchId")),
            "switch" => {
                let want = cond.get("value").map(|v| v.as_bool()).unwrap_or(true);
                self.sw(gi("switchId")) == want
            }
            "variable" | "variableCompare" => {
                let v = self.var(gi("variableId"));
                let rhs = gi("value");
                match cond.get("op").and_then(|v| v.as_str()).unwrap_or("==") {
                    "==" => v == rhs,
                    "!=" => v != rhs,
                    ">=" => v >= rhs,
                    "<=" => v <= rhs,
                    ">" => v > rhs,
                    "<" => v < rhs,
                    _ => false,
                }
            }
            "inputKey" => {
                let key = cond.get("key").and_then(|v| v.as_str()).unwrap_or("");
                inputs.iter().any(|i| i == key)
            }
            "always" => true,
            "" => false,
            other => {
                *self
                    .stats
                    .counted_conditions
                    .entry(other.to_string())
                    .or_insert(0) += 1;
                false
            }
        }
    }

    fn enter_action(&mut self, b_side: bool, to: usize) {
        let (def_idx, name) = {
            let f = if b_side { &self.b } else { &self.a };
            let def = &self.proj.objects[f.def];
            let name = def
                .actions
                .get(to)
                .map(|a| a.name.clone())
                .unwrap_or_default();
            (f.def, name)
        };
        {
            let f = if b_side { &mut self.b } else { &mut self.a };
            f.action = to;
            f.clock = 0;
            f.attack = None;
            f.hit_done = false;
        }
        self.log.push(format!(
            "[{} action {to}: {name}]",
            if b_side { "B" } else { "A" }
        ));
        let cmds = self.proj.objects[def_idx]
            .actions
            .get(to)
            .map(|a| a.cmds.clone())
            .unwrap_or_default();
        for cmd in &cmds {
            self.exec_cmd(b_side, cmd);
        }
    }

    fn exec_cmd(&mut self, b_side: bool, cmd: &Cmd) {
        self.stats.commands_run += 1;
        let p = &cmd.payload;
        let gi = |k: &str| p.get(k).map(|v| v.as_i64()).unwrap_or(0);
        match cmd.name.as_str() {
            "switchVariableChange" => {
                if p.get("variableId").is_some() {
                    if p.get("addValue").is_some() {
                        *self.vars.entry(gi("variableId")).or_insert(0) += gi("addValue");
                    } else {
                        self.vars.insert(gi("variableId"), gi("value"));
                    }
                }
                if p.get("switchId").is_some() {
                    let on = p.get("value").map(|v| v.as_bool()).unwrap_or(true);
                    self.switches.insert(gi("switchId"), on);
                }
            }
            "attackSetting" => {
                let range = if p.get("range").is_some() {
                    gi("range")
                } else {
                    60
                };
                let f = if b_side { &mut self.b } else { &mut self.a };
                let dmg = f.attack.map(|a| a.damage).unwrap_or(0);
                f.attack = Some(Attack { damage: dmg, range });
            }
            "attackChange" => {
                let f = if b_side { &mut self.b } else { &mut self.a };
                let range = f.attack.map(|a| a.range).unwrap_or(60);
                f.attack = Some(Attack {
                    damage: gi("value"),
                    range,
                });
            }
            "objectCreate" => {
                let oid = gi("objectId");
                if let Some(def_idx) = self.proj.objects.iter().position(|o| o.id == oid) {
                    let (x, facing) = {
                        let f = if b_side { &self.b } else { &self.a };
                        (f.x, if b_side { -1 } else { 1 })
                    };
                    let dmg = self.proj.objects[def_idx].projectile_damage;
                    self.projectiles.push(Projectile {
                        def: def_idx,
                        x: x + facing * 12,
                        vx: facing * 6,
                        target_b: !b_side,
                        damage: dmg,
                        life: 90,
                    });
                    self.log.push(format!(
                        "[projectile: object {oid} dmg {dmg} from {}]",
                        if b_side { "B" } else { "A" }
                    ));
                }
            }
            "soundPlay" => {
                let name = p
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                self.log.push(format!("[sound: {name}]"));
            }
            "objectMove" => {
                if p.get("behindOpponent").map(|v| v.as_bool()) == Some(true) {
                    let opp_x = if b_side { self.a.x } else { self.b.x };
                    let f = if b_side { &mut self.b } else { &mut self.a };
                    f.x = (opp_x + if b_side { -40 } else { 40 }).clamp(STAGE_MIN, STAGE_MAX);
                } else if p.get("dx").is_some() {
                    let f = if b_side { &mut self.b } else { &mut self.a };
                    f.x = (f.x + gi("dx")).clamp(STAGE_MIN, STAGE_MAX);
                }
            }
            "wait" => {
                // Duration semantics live in waitTime link
                // conditions; a wait command is counted, not timed.
            }
            other => {
                *self
                    .stats
                    .counted_commands
                    .entry(other.to_string())
                    .or_insert(0) += 1;
            }
        }
        for child in &cmd.children {
            self.exec_cmd(b_side, child);
        }
    }

    /// One fixed step. Inputs are the verb lists for A and B.
    pub fn step(&mut self, inputs_a: &[String], inputs_b: &[String]) {
        if self.over {
            return;
        }
        self.stats.steps += 1;
        // 1. Link evaluation + action entry, A then B.
        for b_side in [false, true] {
            let inputs = if b_side { inputs_b } else { inputs_a };
            let hp_var = if b_side { self.hp_b } else { self.hp_a };
            let (cur_action, def_idx) = {
                let f = if b_side { &self.b } else { &self.a };
                (f.action, f.def)
            };
            let links: Vec<Link> = self.proj.objects[def_idx]
                .links
                .iter()
                .filter(|l| l.from == cur_action)
                .cloned()
                .collect();
            for link in links {
                let f = if b_side { &self.b } else { &self.a }.clone();
                if self.cond_holds(&f, &link.cond_name, &link.cond, inputs, hp_var) {
                    self.enter_action(b_side, link.to);
                    break;
                }
            }
        }
        // 2. Movement (neutral action only) + jump physics.
        for b_side in [false, true] {
            let inputs = if b_side { inputs_b } else { inputs_a };
            let f = if b_side { &mut self.b } else { &mut self.a };
            if f.action == 0 {
                if inputs.iter().any(|i| i == "right") {
                    f.x = (f.x + WALK).clamp(STAGE_MIN, STAGE_MAX);
                }
                if inputs.iter().any(|i| i == "left") {
                    f.x = (f.x - WALK).clamp(STAGE_MIN, STAGE_MAX);
                }
                if inputs.iter().any(|i| i == "jump") && f.y == 0 {
                    f.vy = JUMP_VY;
                }
            }
            if f.y > 0 || f.vy > 0 {
                f.y += f.vy;
                f.vy -= 1;
                if f.y <= 0 {
                    f.y = 0;
                    f.vy = 0;
                }
            }
        }
        // 3. Hit resolution, A attacks then B.
        for b_side in [false, true] {
            let att_b = b_side;
            let (spec, ax, done, clock) = {
                let f = if att_b { &self.b } else { &self.a };
                (f.attack, f.x, f.hit_done, f.clock)
            };
            if let Some(spec) = spec
                && !done
                && clock < 3
            {
                let (dx, dy, def_inputs) = {
                    let d = if att_b { &self.a } else { &self.b };
                    (d.x, d.y, if att_b { inputs_a } else { inputs_b })
                };
                if (ax - dx).abs() <= spec.range && dy == 0 {
                    let def_action = if att_b { self.a.action } else { self.b.action };
                    let guarded = def_action == 3 || def_inputs.iter().any(|i| i == "guard");
                    let def_hp_var = if att_b { self.hp_a } else { self.hp_b };
                    if guarded {
                        self.stats.guarded += 1;
                        self.log.push(format!(
                            "[guarded: {} -> {} dmg {} blocked]",
                            if att_b { "B" } else { "A" },
                            if att_b { "A" } else { "B" },
                            spec.damage
                        ));
                    } else {
                        let hp = self.var(def_hp_var) - spec.damage;
                        self.vars.insert(def_hp_var, hp);
                        self.stats.hits += 1;
                        self.log.push(format!(
                            "[hit: {} -> {} dmg {} hp {}]",
                            if att_b { "B" } else { "A" },
                            if att_b { "A" } else { "B" },
                            spec.damage,
                            hp
                        ));
                        if hp <= 0 {
                            self.stats.kos += 1;
                            self.over = true;
                            self.log
                                .push(format!("[KO: {} falls]", if att_b { "A" } else { "B" }));
                        }
                    }
                    let f = if att_b { &mut self.b } else { &mut self.a };
                    f.hit_done = true;
                }
            }
        }
        // 4. Projectiles.
        let mut keep = Vec::new();
        for mut pr in std::mem::take(&mut self.projectiles) {
            pr.x += pr.vx;
            pr.life -= 1;
            let (tx, ty, t_inputs, t_action, t_hp_var) = {
                let t = if pr.target_b { &self.b } else { &self.a };
                (
                    t.x,
                    t.y,
                    if pr.target_b { inputs_b } else { inputs_a },
                    t.action,
                    if pr.target_b { self.hp_b } else { self.hp_a },
                )
            };
            let mut dead = pr.life == 0 || !(STAGE_MIN..=STAGE_MAX).contains(&pr.x);
            if !dead && (pr.x - tx).abs() <= 10 && ty == 0 {
                let guarded = t_action == 3 || t_inputs.iter().any(|i| i == "guard");
                if guarded {
                    self.stats.guarded += 1;
                    self.log.push("[guarded: projectile blocked]".to_string());
                } else {
                    let hp = self.var(t_hp_var) - pr.damage;
                    self.vars.insert(t_hp_var, hp);
                    self.stats.hits += 1;
                    self.log.push(format!(
                        "[hit: projectile -> {} dmg {} hp {}]",
                        if pr.target_b { "B" } else { "A" },
                        pr.damage,
                        hp
                    ));
                    if hp <= 0 {
                        self.stats.kos += 1;
                        self.over = true;
                        self.log.push(format!(
                            "[KO: {} falls]",
                            if pr.target_b { "B" } else { "A" }
                        ));
                    }
                }
                dead = true;
            }
            if !dead {
                keep.push(pr);
            }
        }
        self.projectiles = keep;
        // 5. Clocks.
        self.a.clock += 1;
        self.b.clock += 1;
    }

    // ----- save / load -----

    pub fn save_state(&self) -> String {
        let mut out = String::from("{");
        out += &format!("\"steps\":{}", self.stats.steps);
        let vars: Vec<String> = self
            .vars
            .iter()
            .map(|(k, v)| format!("[{k},{v}]"))
            .collect();
        out += &format!(",\"variables\":[{}]", vars.join(","));
        let sws: Vec<String> = self
            .switches
            .iter()
            .filter(|(_, v)| **v)
            .map(|(k, _)| k.to_string())
            .collect();
        out += &format!(",\"switchesOn\":[{}]", sws.join(","));
        let fs = |f: &Fighter| {
            format!(
                "{{\"action\":{},\"clock\":{},\"x\":{},\"y\":{}}}",
                f.action, f.clock, f.x, f.y
            )
        };
        out += &format!(",\"a\":{},\"b\":{}", fs(&self.a), fs(&self.b));
        out += &format!(",\"over\":{}", self.over);
        out += "}";
        out
    }

    pub fn load_state(&mut self, text: &str) -> Result<(), String> {
        let v = json::parse(text)?;
        self.stats.steps = v.get("steps").map(|x| x.as_i64()).unwrap_or(0) as u64;
        self.vars.clear();
        if let Some(arr) = v.get("variables").and_then(|x| x.as_arr_opt()) {
            for pair in arr {
                if let (Some(k), Some(val)) = (pair.idx(0), pair.idx(1)) {
                    self.vars.insert(k.as_i64(), val.as_i64());
                }
            }
        }
        for (_, on) in self.switches.iter_mut() {
            *on = false;
        }
        if let Some(arr) = v.get("switchesOn").and_then(|x| x.as_arr_opt()) {
            for id in arr {
                self.switches.insert(id.as_i64(), true);
            }
        }
        for (b_side, key) in [(false, "a"), (true, "b")] {
            if let Some(fv) = v.get(key) {
                let f = if b_side { &mut self.b } else { &mut self.a };
                f.action = fv.get("action").map(|x| x.as_i64()).unwrap_or(0) as usize;
                f.clock = fv.get("clock").map(|x| x.as_i64()).unwrap_or(0) as u64;
                f.x = fv.get("x").map(|x| x.as_i64()).unwrap_or(f.x);
                f.y = fv.get("y").map(|x| x.as_i64()).unwrap_or(0);
                f.attack = None;
                f.hit_done = false;
            }
        }
        self.over = v.get("over").map(|x| x.as_bool()).unwrap_or(false);
        self.projectiles.clear();
        Ok(())
    }
}

// ---------- scripted play ----------

fn parse_inputs(s: &str) -> Vec<String> {
    if s == "-" || s.is_empty() {
        Vec::new()
    } else {
        s.split(',').map(|x| x.trim().to_string()).collect()
    }
}

/// Verb script for a fight: `step <n> <inputsA> <inputsB>` (inputs
/// comma-separated or `-`), `assert-var <id> <n>`,
/// `assert-hp <A|B> <n>`, `assert-action <A|B> <idx>`,
/// `assert-x <A|B> <n>`, `save <path>`, `load <path>`, `state`,
/// `quit`. Returns (log lines, result); a failed assert is an Err
/// naming the line.
pub fn run_fight_script(mut fight: Fight, script: &str) -> (Vec<String>, Result<(), String>) {
    fight.log.push("[fight start]".to_string());
    let mut result = Ok(());
    'verbs: for (ln, raw) in script.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let arg = |i: usize| parts.get(i).copied().unwrap_or("");
        let num = |i: usize| arg(i).parse::<i64>().unwrap_or(0);
        let side = |i: usize| arg(i) == "B";
        let fail =
            |msg: String| -> Result<(), String> { Err(format!("script line {}: {msg}", ln + 1)) };
        match parts[0] {
            "step" => {
                let n = num(1).max(0);
                let ia = parse_inputs(arg(2));
                let ib = parse_inputs(arg(3));
                for _ in 0..n {
                    fight.step(&ia, &ib);
                }
            }
            "assert-var" => {
                if fight.var(num(1)) != num(2) {
                    result = fail(format!(
                        "assert-var {} {} — actual {}",
                        num(1),
                        num(2),
                        fight.var(num(1))
                    ));
                    break 'verbs;
                }
            }
            "assert-hp" => {
                let actual = fight.hp(side(1));
                if actual != num(2) {
                    result = fail(format!("assert-hp {} {} — actual {actual}", arg(1), num(2)));
                    break 'verbs;
                }
            }
            "assert-action" => {
                let actual = fight.action_of(side(1));
                if actual as i64 != num(2) {
                    result = fail(format!(
                        "assert-action {} {} — actual {actual}",
                        arg(1),
                        num(2)
                    ));
                    break 'verbs;
                }
            }
            "assert-x" => {
                let actual = fight.x_of(side(1));
                if actual != num(2) {
                    result = fail(format!("assert-x {} {} — actual {actual}", arg(1), num(2)));
                    break 'verbs;
                }
            }
            "save" => {
                let text = fight.save_state();
                if let Err(e) = std::fs::write(arg(1), text) {
                    result = fail(format!("save {}: {e}", arg(1)));
                    break 'verbs;
                }
                fight.log.push(format!("[saved: {}]", arg(1)));
            }
            "load" => {
                match std::fs::read_to_string(arg(1))
                    .map_err(|e| e.to_string())
                    .and_then(|t| fight.load_state(&t))
                {
                    Ok(()) => fight.log.push(format!("[loaded: {}]", arg(1))),
                    Err(e) => {
                        result = fail(format!("load {}: {e}", arg(1)));
                        break 'verbs;
                    }
                }
            }
            "state" => {
                fight.log.push(format!(
                    "state: A obj-action={} x={} hp={} | B obj-action={} x={} hp={} steps={}",
                    fight.a.action,
                    fight.a.x,
                    fight.hp(false),
                    fight.b.action,
                    fight.b.x,
                    fight.hp(true),
                    fight.stats.steps
                ));
            }
            "quit" => break 'verbs,
            other => {
                result = fail(format!("unknown verb {other}"));
                break 'verbs;
            }
        }
    }
    fight.log.push(format!(
        "final stats: steps={} commands_run={} hits={} guarded={} kos={} counted_commands={:?} counted_conditions={:?}",
        fight.stats.steps,
        fight.stats.commands_run,
        fight.stats.hits,
        fight.stats.guarded,
        fight.stats.kos,
        fight.stats.counted_commands,
        fight.stats.counted_conditions
    ));
    if result.is_ok() {
        fight.log.push("SCRIPT OK".to_string());
    }
    (fight.log, result)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut content: Option<String> = None;
    let mut census = false;
    let mut script_path: Option<String> = None;
    let mut fight_args: Option<(i64, i64, i64, i64)> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--content" => {
                content = args.get(i + 1).cloned();
                i += 2;
            }
            "--census" => {
                census = true;
                i += 1;
            }
            "--script" => {
                script_path = args.get(i + 1).cloned();
                i += 2;
            }
            "--fight" => {
                let g = |j: usize| {
                    args.get(i + j)
                        .and_then(|v| v.parse::<i64>().ok())
                        .unwrap_or(0)
                };
                fight_args = Some((g(1), g(2), g(3), g(4)));
                i += 5;
            }
            _ => i += 1,
        }
    }
    let path = content.expect("--content <project.json> required");
    let text = std::fs::read_to_string(&path).expect("project.json readable");
    let proj = match Project::load(&text) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("LOAD FAIL: {e}");
            std::process::exit(2);
        }
    };
    if census {
        for line in proj.census_lines() {
            println!("{line}");
        }
        return;
    }
    let (oa, hpa, ob, hpb) = fight_args.expect("--fight <objA> <hpVarA> <objB> <hpVarB> required");
    let fight = match Fight::new(proj, oa, hpa, ob, hpb) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("FIGHT FAIL: {e}");
            std::process::exit(2);
        }
    };
    let script = match &script_path {
        Some(p) => std::fs::read_to_string(p).expect("script readable"),
        None => {
            eprintln!("--script required for fight mode");
            std::process::exit(2);
        }
    };
    let (lines, result) = run_fight_script(fight, &script);
    for l in &lines {
        println!("{l}");
    }
    if let Err(e) = result {
        eprintln!("SCRIPT FAIL: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests;
