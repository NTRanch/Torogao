//! The world and the tick (spec §6): input → profiles →
//! staging → animation → movement/collision → overlaps →
//! camera → hash, in that exact order, every tick. The sim
//! is a pure function of (scene, documents, input log).

use std::collections::BTreeMap;

use torogao_motion_clip::Clip;
use torogao_render3d::math::{Mat4, Quat, V3};

use crate::anim::{AnimMachine, ModelSkeleton};
use crate::camera::CameraState;
use crate::collision::{Aabb, move_axis};
use crate::error::{Game3dError, Result};
use crate::spec::{
    AnimDoc, CameraSpec, ColliderMode, Component, Entity, FlagVal, Geometry, Input, ProfileCond,
    ProfileDoc, Savestate, Scene, StagingDoc, StepDo, Transform, parse_profile_cond,
};
use crate::staging::RunningStaging;

pub const DT: f64 = 1.0 / 60.0;

/// The caller-owned document set a `World` borrows (the
/// `ArcInputs` borrow discipline: documents and clips
/// outlive the world).
#[derive(Default)]
pub struct Docs {
    pub anims: BTreeMap<String, AnimDoc>,
    pub profiles: BTreeMap<String, ProfileDoc>,
    pub stagings: BTreeMap<String, StagingDoc>,
    /// Loaded clips: anim document id → clip name → clip.
    pub clips: BTreeMap<String, BTreeMap<String, Clip>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Hit {
        tick: u64,
        source: String,
        target: String,
        damage: i64,
    },
    TriggerEnter {
        tick: u64,
        trigger: String,
        entity: String,
    },
    TriggerExit {
        tick: u64,
        trigger: String,
        entity: String,
    },
    Named {
        tick: u64,
        name: String,
    },
}

pub(crate) struct ProfileRt {
    pub state: String,
    pub tick: u32,
    pub hp: i64,
}

pub(crate) struct Ent<'a> {
    pub transform: Transform,
    pub active: bool,
    pub alive: bool,
    pub vy: f64,
    pub grounded: bool,
    pub desired: [f64; 2],
    pub speed: f64,
    pub anim: Option<AnimMachine<'a>>,
    pub profile: Option<ProfileRt>,
    pub dash_left: u32,
    pub dash_dir: [f64; 2],
    pub triggers: Vec<String>,
    pub hit_taken: bool,
}

pub struct World<'a> {
    pub(crate) scene: &'a Scene,
    pub(crate) docs: &'a Docs,
    pub(crate) ents: Vec<Ent<'a>>,
    pub(crate) tick: u64,
    pub(crate) flags: BTreeMap<String, FlagVal>,
    pub(crate) stagings: Vec<RunningStaging>,
    pub(crate) pending_hits: Vec<(usize, usize, i64)>,
    pub(crate) trigger_overlaps: Vec<(usize, usize)>,
    pub(crate) camera: CameraState,
    pub(crate) player: usize,
    pub(crate) last_hash: String,
    /// Remaining hitstop freeze ticks (addendum §10):
    /// while > 0, steps 3 (staging) and 4 (animation) do
    /// not advance; the world tick and hash chain do.
    pub(crate) hitstop_left: u32,
}

fn missing(doc: &str, kind: &str, id: &str) -> Game3dError {
    Game3dError::MissingRef {
        doc: doc.into(),
        kind: kind.into(),
        id: id.into(),
    }
}

impl<'a> World<'a> {
    pub fn load(
        scene: &'a Scene,
        docs: &'a Docs,
        skeletons: &'a BTreeMap<String, ModelSkeleton>,
    ) -> Result<World<'a>> {
        // Parent chains: refs exist, depth bounded, acyclic
        // (a cycle walks past the depth bound and refuses).
        for e in &scene.entities {
            let mut depth = 0usize;
            let mut cur = e;
            while let Some(p) = &cur.parent {
                depth += 1;
                if depth > crate::spec::MAX_PARENT_DEPTH {
                    return Err(Game3dError::BadType {
                        doc: "scene".into(),
                        field: "parent".into(),
                        want: "an acyclic parent chain of depth <= 32".into(),
                    });
                }
                cur = scene
                    .entity(p)
                    .ok_or_else(|| missing("scene", "parent entity", p))?;
            }
        }
        let mut player_count = 0usize;
        let mut player_idx = 0usize;
        for (i, e) in scene.entities.iter().enumerate() {
            let mut anim_id: Option<&str> = None;
            for c in &e.components {
                match c {
                    Component::Player => {
                        player_count += 1;
                        player_idx = i;
                    }
                    Component::SkinnedActor { model, anim, .. } => {
                        if !docs.anims.contains_key(anim) {
                            return Err(missing("scene", "anim document", anim));
                        }
                        if !skeletons.contains_key(model) {
                            return Err(missing("scene", "model skeleton", model));
                        }
                        anim_id = Some(anim);
                    }
                    Component::Behaviour { profile } => {
                        let prof = docs
                            .profiles
                            .get(profile)
                            .ok_or_else(|| missing("scene", "profile document", profile))?;
                        for st in &prof.states {
                            if let Some(s) = &st.staging {
                                if !docs.stagings.contains_key(s) {
                                    return Err(missing("profile", "staging document", s));
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            // A behaviour's anim states must exist in the
            // entity's anim document.
            for c in &e.components {
                if let Component::Behaviour { profile } = c {
                    let prof = &docs.profiles[profile];
                    let anim = anim_id.ok_or_else(|| {
                        missing("scene", "skinned_actor for behaviour entity", &e.id)
                    })?;
                    let adoc = &docs.anims[anim];
                    for st in &prof.states {
                        if adoc.state(&st.anim).is_none() {
                            return Err(missing("profile", "anim state", &st.anim));
                        }
                    }
                    if prof.state(&prof.initial).is_none() {
                        return Err(missing("profile", "initial state", &prof.initial));
                    }
                }
            }
            let _ = anim_id;
        }
        if player_count != 1 {
            return Err(Game3dError::BadType {
                doc: "scene".into(),
                field: "player".into(),
                want: "exactly one entity with a player component".into(),
            });
        }
        // Anim-state staging bindings + staging step refs.
        for adoc in docs.anims.values() {
            for st in &adoc.states {
                if let Some(s) = &st.staging {
                    if !docs.stagings.contains_key(s) {
                        return Err(missing("anim", "staging document", s));
                    }
                }
            }
        }
        for sdoc in docs.stagings.values() {
            for step in &sdoc.steps {
                match &step.action {
                    StepDo::HitboxOn { collider, .. } | StepDo::HitboxOff { collider, .. } => {
                        let target = scene
                            .entity(collider)
                            .ok_or_else(|| missing("staging", "hitbox entity", collider))?;
                        let has_hitbox = target.components.iter().any(|c| {
                            matches!(
                                c,
                                Component::Collider {
                                    mode: ColliderMode::Hitbox,
                                    ..
                                }
                            )
                        });
                        if !has_hitbox {
                            return Err(missing("staging", "hitbox collider on entity", collider));
                        }
                    }
                    StepDo::Spawn { target } | StepDo::Despawn { target } => {
                        if scene.entity(target).is_none() {
                            return Err(missing("staging", "entity", target));
                        }
                    }
                    StepDo::Camera { keys } => {
                        for k in keys {
                            if k.look_at != "self" && scene.entity(&k.look_at).is_none() {
                                return Err(missing(
                                    "staging",
                                    "camera look_at entity",
                                    &k.look_at,
                                ));
                            }
                        }
                    }
                    StepDo::Play { target, state } => {
                        if target != "self" && scene.entity(target).is_none() {
                            return Err(missing("staging", "play target entity", target));
                        }
                        let known = docs.anims.values().any(|a| a.state(state).is_some());
                        if !known {
                            return Err(missing("staging", "anim state", state));
                        }
                    }
                    _ => {}
                }
            }
        }
        if let CameraSpec::Follow { target, .. } = &scene.camera {
            if scene.entity(target).is_none() {
                return Err(missing("scene", "camera target entity", target));
            }
        }

        let mut ents = Vec::with_capacity(scene.entities.len());
        for e in &scene.entities {
            let mut anim = None;
            let mut profile = None;
            for c in &e.components {
                match c {
                    Component::SkinnedActor {
                        model,
                        anim: anim_id,
                        ..
                    } => {
                        let adoc = &docs.anims[anim_id];
                        let clips = docs
                            .clips
                            .get(anim_id)
                            .ok_or_else(|| missing("scene", "clips for anim document", anim_id))?;
                        anim = Some(AnimMachine::bind(adoc, &skeletons[model], clips)?);
                    }
                    Component::Behaviour { profile: pid } => {
                        let prof = &docs.profiles[pid];
                        profile = Some(ProfileRt {
                            state: prof.initial.clone(),
                            tick: 0,
                            hp: prof.hp,
                        });
                    }
                    _ => {}
                }
            }
            ents.push(Ent {
                transform: e.transform,
                active: true,
                alive: true,
                vy: 0.0,
                grounded: false,
                desired: [0.0, 0.0],
                speed: 0.0,
                anim,
                profile,
                dash_left: 0,
                dash_dir: [0.0, 0.0],
                triggers: Vec::new(),
                hit_taken: false,
            });
        }
        // Profile entry at load: set the anim state each
        // profile starts in.
        for i in 0..ents.len() {
            if let Some(pr) = &ents[i].profile {
                let initial = pr.state.clone();
                let prof_anim = {
                    let pid = scene.entities[i]
                        .components
                        .iter()
                        .find_map(|c| match c {
                            Component::Behaviour { profile } => Some(profile.clone()),
                            _ => None,
                        })
                        .expect("profile runtime implies behaviour component");
                    docs.profiles[&pid].state(&initial).map(|s| s.anim.clone())
                };
                if let (Some(anim_name), Some(machine)) = (prof_anim, &mut ents[i].anim) {
                    machine.set_state(&anim_name, 0);
                }
            }
        }
        let player_pos = Self::entity_position_of(scene, &ents, player_idx);
        let camera = CameraState::new(&scene.camera, player_pos);
        let mut world = World {
            scene,
            docs,
            ents,
            tick: 0,
            flags: BTreeMap::new(),
            stagings: Vec::new(),
            pending_hits: Vec::new(),
            trigger_overlaps: Vec::new(),
            camera,
            player: player_idx,
            last_hash: String::new(),
            hitstop_left: 0,
        };
        world.last_hash = world.state_hash();
        Ok(world)
    }

    fn entity_position_of(scene: &Scene, ents: &[Ent<'a>], idx: usize) -> V3 {
        let mut m = Mat4::IDENTITY;
        let mut chain = vec![idx];
        let mut cur = idx;
        while let Some(p) = &scene.entities[cur].parent {
            cur = scene
                .entities
                .iter()
                .position(|e| &e.id == p)
                .expect("parent validated at load");
            chain.push(cur);
        }
        for &i in chain.iter().rev() {
            m = m.multiply(ents[i].transform.mat4());
        }
        m.translation()
    }

    pub fn entity_index(&self, id: &str) -> Option<usize> {
        self.scene.entities.iter().position(|e| e.id == id)
    }

    pub fn entity_position(&self, idx: usize) -> V3 {
        Self::entity_position_of(self.scene, &self.ents, idx)
    }

    pub fn entity_id(&self, idx: usize) -> &str {
        &self.scene.entities[idx].id
    }

    pub fn tick(&self) -> u64 {
        self.tick
    }

    pub fn state_hash(&self) -> String {
        crate::save::build(self).hash()
    }

    pub fn last_hash(&self) -> &str {
        &self.last_hash
    }

    pub fn flags(&self) -> &BTreeMap<String, FlagVal> {
        &self.flags
    }

    pub fn camera(&self) -> CameraState {
        self.camera
    }

    // -- render-bridge accessors (render.rs) --

    pub fn scene_ref(&self) -> &'a Scene {
        self.scene
    }

    pub fn player_index(&self) -> usize {
        self.player
    }

    pub(crate) fn ent_active(&self, i: usize) -> bool {
        self.ents[i].active
    }

    pub(crate) fn ent_transform(&self, i: usize) -> Transform {
        self.ents[i].transform
    }

    pub fn player_pose(&self) -> Result<Vec<(String, torogao_motion_clip::BonePose)>> {
        match &self.ents[self.player].anim {
            Some(m) => m.pose(),
            None => Err(Game3dError::Render {
                msg: "player entity has no anim machine".into(),
            }),
        }
    }

    pub fn anim_state_of(&self, idx: usize) -> Option<&str> {
        self.ents[idx].anim.as_ref().map(|m| m.state())
    }

    pub fn profile_state_of(&self, idx: usize) -> Option<&str> {
        self.ents[idx].profile.as_ref().map(|p| p.state.as_str())
    }

    pub fn hp_of(&self, idx: usize) -> Option<i64> {
        self.ents[idx].profile.as_ref().map(|p| p.hp)
    }

    pub fn stagings_active(&self) -> usize {
        self.stagings.len()
    }

    /// Hitstop freeze ticks remaining (addendum §10).
    pub fn hitstop_left(&self) -> u32 {
        self.hitstop_left
    }

    /// The named entity's anim state tick, if it has an
    /// anim machine.
    pub fn anim_tick_of(&self, idx: usize) -> Option<u32> {
        self.ents[idx].anim.as_ref().map(|m| m.tick())
    }

    pub fn save_armed(&self) -> bool {
        // Standing in a save point's trigger volume arms
        // saving (spec §2).
        let p = self.player;
        self.trigger_overlaps.iter().any(|&(t, d)| {
            d == p
                && self.scene.entities[t]
                    .components
                    .iter()
                    .any(|c| matches!(c, Component::SavePoint))
        })
    }

    // -- save/restore plumbing (save.rs) --

    pub(crate) fn scene_entities(&self) -> &'a [Entity] {
        &self.scene.entities
    }

    pub(crate) fn ent(&self, i: usize) -> &Ent<'a> {
        &self.ents[i]
    }

    pub(crate) fn scene_id(&self) -> &str {
        &self.scene.id
    }

    pub(crate) fn tick_count(&self) -> u64 {
        self.tick
    }

    pub(crate) fn camera_mode_name(&self) -> String {
        if self.stagings.iter().any(|s| s.camera_keys.is_some()) {
            "staging".to_string()
        } else {
            self.scene.camera.mode_name().to_string()
        }
    }

    pub(crate) fn restore(&mut self, save: &Savestate) {
        self.tick = save.tick;
        self.hitstop_left = save.hitstop_ticks;
        self.flags = save.flags.clone();
        self.stagings.clear();
        self.pending_hits.clear();
        self.trigger_overlaps.clear();
        for i in 0..self.ents.len() {
            let id = self.scene.entities[i].id.clone();
            if let Some(e) = save.entities.get(&id) {
                self.ents[i].transform = e.transform;
                self.ents[i].active = e.active;
                self.ents[i].alive = e.alive;
                self.ents[i].vy = 0.0;
                self.ents[i].dash_left = 0;
                self.ents[i].desired = [0.0, 0.0];
                self.ents[i].triggers.clear();
                self.ents[i].hit_taken = false;
                if let (Some(machine), Some(state)) = (&mut self.ents[i].anim, &e.anim_state) {
                    machine.set_state(state, e.anim_tick);
                }
                if let (Some(pr), Some(state)) = (&mut self.ents[i].profile, &e.profile_state) {
                    pr.state = state.clone();
                    pr.tick = 0;
                    if let Some(hp) = e.hp {
                        pr.hp = hp;
                    }
                }
            }
        }
        let player_pos = self.entity_position(self.player);
        self.camera = CameraState::new(&self.scene.camera, player_pos);
        self.last_hash = self.state_hash();
    }

    fn root_of(&self, mut idx: usize) -> usize {
        while let Some(p) = &self.scene.entities[idx].parent {
            idx = self.entity_index(p).expect("parent validated at load");
        }
        idx
    }

    /// World AABB of an entity's first collider of `mode`
    /// (colliders are authored axis-aligned; the entity's
    /// world translation positions them — rotation applies
    /// to rendering, not to the kinematic box, stated in
    /// spec §6 step 5's terms).
    fn collider_aabb(&self, idx: usize, mode: ColliderMode) -> Option<Aabb> {
        let pos = self.entity_position(idx);
        for c in &self.scene.entities[idx].components {
            if let Component::Collider { shape, mode: m } = c {
                if *m == mode {
                    let (min, max) = shape.local_aabb();
                    return Some(Aabb {
                        min: [min[0] + pos.x, min[1] + pos.y, min[2] + pos.z],
                        max: [max[0] + pos.x, max[1] + pos.y, max[2] + pos.z],
                    });
                }
            }
        }
        None
    }

    fn static_blockers(&self, mover: usize) -> Vec<Aabb> {
        let mut out = Vec::new();
        for piece in &self.scene.pieces {
            if !piece.collider_box {
                continue;
            }
            if let Geometry::Box(size) = piece.geometry {
                // AABB of the transformed box's corners
                // (spec §2).
                let m = piece.transform.mat4();
                let mut min = [f64::INFINITY; 3];
                let mut max = [f64::NEG_INFINITY; 3];
                for cx in [-0.5, 0.5] {
                    for cy in [-0.5, 0.5] {
                        for cz in [-0.5, 0.5] {
                            let p = m.transform_point(V3::new(
                                cx * size[0],
                                cy * size[1],
                                cz * size[2],
                            ));
                            for a in 0..3 {
                                let v = [p.x, p.y, p.z][a];
                                if v < min[a] {
                                    min[a] = v;
                                }
                                if v > max[a] {
                                    max[a] = v;
                                }
                            }
                        }
                    }
                }
                out.push(Aabb { min, max });
            }
        }
        for (i, e) in self.scene.entities.iter().enumerate() {
            if i == mover || !self.ents[i].active {
                continue;
            }
            let has_static = e.components.iter().any(|c| {
                matches!(
                    c,
                    Component::Collider {
                        mode: ColliderMode::Static,
                        ..
                    }
                )
            });
            if has_static {
                if let Some(b) = self.collider_aabb(i, ColliderMode::Static) {
                    out.push(b);
                }
            }
            let has_dynamic = e.components.iter().any(|c| {
                matches!(
                    c,
                    Component::Collider {
                        mode: ColliderMode::Dynamic,
                        ..
                    }
                )
            });
            if has_dynamic {
                if let Some(b) = self.collider_aabb(i, ColliderMode::Dynamic) {
                    out.push(b);
                }
            }
        }
        out
    }

    fn start_staging(&mut self, owner: usize, staging_id: &str) {
        self.stagings.retain(|s| s.owner != owner);
        if let Some(doc) = self.docs.stagings.get(staging_id) {
            self.stagings.push(RunningStaging::new(doc, owner));
        }
    }

    /// Enter an anim state on an entity; a state carrying a
    /// staging binding starts that staging (§6 step 1).
    fn enter_anim_state(&mut self, idx: usize, state: &str) {
        if self.ents[idx].anim.is_none() {
            return;
        }
        let staging = self
            .anim_doc_of(idx)
            .and_then(|d| d.state(state))
            .and_then(|s| s.staging.clone());
        if let Some(machine) = &mut self.ents[idx].anim {
            machine.set_state(state, 0);
        }
        if let Some(s) = staging {
            self.start_staging(idx, &s);
        }
    }

    fn anim_doc_of(&self, idx: usize) -> Option<&'a AnimDoc> {
        for c in &self.scene.entities[idx].components {
            if let Component::SkinnedActor { anim, .. } = c {
                return self.docs.anims.get(anim);
            }
        }
        None
    }

    fn profile_doc_of(&self, idx: usize) -> Option<&'a ProfileDoc> {
        for c in &self.scene.entities[idx].components {
            if let Component::Behaviour { profile } = c {
                return self.docs.profiles.get(profile);
            }
        }
        None
    }

    /// One tick of the contract (spec §6, steps 1–8 in
    /// order). Returns the tick's events in contract order.
    pub fn step(&mut self, input: &Input) -> Result<Vec<Event>> {
        let tick = self.tick;
        // Hitstop (addendum §10): a tick that starts with
        // freeze ticks remaining is a frozen tick — steps
        // 3 and 4 do not advance; the remaining count is
        // spent at the hash step. Input, profiles,
        // movement, overlaps and camera run as usual.
        let frozen = self.hitstop_left > 0;
        let mut events: Vec<Event> = Vec::new();
        for e in &mut self.ents {
            e.triggers.clear();
            e.hit_taken = false;
            e.desired = [0.0, 0.0];
        }

        // -- Pending hits land first: their effects are
        // visible to steps 2–4 of THIS tick (they were
        // raised by step 6 of the previous tick; spec §6
        // step 6's "next tick" rule).
        let pending = std::mem::take(&mut self.pending_hits);
        for (_, target, damage) in &pending {
            if let Some(pr) = &mut self.ents[*target].profile {
                pr.hp -= damage;
            }
            self.ents[*target].hit_taken = true;
            self.ents[*target].triggers.push("hit".to_string());
        }

        // -- Step 1: input drives the player.
        {
            let p = self.player;
            let tuning = self.scene.player;
            let mv = input.move_;
            let len = (mv[0] * mv[0] + mv[1] * mv[1]).sqrt();
            let dir = if len > 1.0 {
                [mv[0] / len, mv[1] / len]
            } else {
                mv
            };
            if input.dash && self.ents[p].dash_left == 0 && len > 0.0 {
                self.ents[p].dash_left = tuning.dash_ticks;
                self.ents[p].dash_dir = [mv[0] / len, mv[1] / len];
            }
            if self.ents[p].dash_left > 0 {
                let d = self.ents[p].dash_dir;
                self.ents[p].desired = [d[0] * tuning.dash_speed, d[1] * tuning.dash_speed];
                self.ents[p].dash_left -= 1;
            } else {
                self.ents[p].desired = [dir[0] * tuning.speed, dir[1] * tuning.speed];
            }
            if input.jump && self.ents[p].grounded {
                self.ents[p].vy = tuning.jump_speed;
                self.ents[p].grounded = false;
            }
            if input.attack {
                self.ents[p].triggers.push("attack".to_string());
            }
        }

        // -- Step 2: behaviour profiles.
        for i in 0..self.ents.len() {
            if !self.ents[i].active {
                continue;
            }
            let prof = match self.profile_doc_of(i) {
                Some(p) => p,
                None => continue,
            };
            let (cur_state, cur_tick, hp, hit_taken) = {
                let pr = self.ents[i]
                    .profile
                    .as_ref()
                    .expect("profile doc implies runtime");
                (pr.state.clone(), pr.tick, pr.hp, self.ents[i].hit_taken)
            };
            let target_idx = prof
                .state(&cur_state)
                .and_then(|s| s.move_target.as_ref())
                .and_then(|id| self.entity_index(id))
                .unwrap_or(self.player);
            let dist = {
                let a = self.entity_position(i);
                let b = self.entity_position(target_idx);
                a.minus(b).length()
            };
            let anim_end = self.ents[i]
                .anim
                .as_ref()
                .map(|m| {
                    m.ended()
                        && prof
                            .state(&cur_state)
                            .map(|s| s.anim == m.state())
                            .unwrap_or(false)
                })
                .unwrap_or(false);
            let mut entered: Option<String> = None;
            for t in &prof.transitions {
                if t.from != "*" && t.from != cur_state {
                    continue;
                }
                if t.from == "*" && t.to == cur_state {
                    continue;
                }
                let cond = parse_profile_cond("profile", &t.on)
                    .expect("conditions validated at parse time");
                let hit = match cond {
                    ProfileCond::DistLt(x) => dist < x,
                    ProfileCond::DistGt(x) => dist > x,
                    ProfileCond::Timer(n) => cur_tick >= n,
                    ProfileCond::AnimEnd => anim_end,
                    ProfileCond::HitTaken => hit_taken,
                    ProfileCond::HpLe(x) => hp <= x,
                    ProfileCond::HpGt(x) => hp > x,
                    ProfileCond::Flag(name) => {
                        self.flags.get(&name).map(FlagVal::truthy).unwrap_or(false)
                    }
                    ProfileCond::NoFlag(name) => {
                        !self.flags.get(&name).map(FlagVal::truthy).unwrap_or(false)
                    }
                };
                if hit {
                    entered = Some(t.to.clone());
                    break;
                }
            }
            if let Some(next) = entered {
                let st = prof
                    .state(&next)
                    .expect("transition targets validated at load");
                let anim_name = st.anim.clone();
                let staging = st.staging.clone();
                {
                    let pr = self.ents[i].profile.as_mut().expect("runtime");
                    pr.state = next;
                    pr.tick = 0;
                }
                self.enter_anim_state(i, &anim_name);
                if let Some(s) = staging {
                    self.start_staging(i, &s);
                }
            } else {
                self.ents[i].profile.as_mut().expect("runtime").tick += 1;
            }
            // Move directive of the (possibly new) state.
            let cur = self.ents[i]
                .profile
                .as_ref()
                .expect("runtime")
                .state
                .clone();
            if let Some(st) = prof.state(&cur) {
                if let Some(speed) = st.move_speed {
                    let target = st
                        .move_target
                        .as_ref()
                        .and_then(|id| self.entity_index(id))
                        .unwrap_or(self.player);
                    let a = self.entity_position(i);
                    let b = self.entity_position(target);
                    let d = [b.x - a.x, b.z - a.z];
                    let l = (d[0] * d[0] + d[1] * d[1]).sqrt();
                    if l > 1e-9 {
                        self.ents[i].desired = [d[0] / l * speed, d[1] / l * speed];
                    }
                }
            }
            let hp_now = self.ents[i].profile.as_ref().expect("runtime").hp;
            self.ents[i].alive = hp_now > 0;
        }

        // -- Step 3: stagings advance; due steps fire in
        // document order. Frozen under hitstop (§10).
        if !frozen {
            let mut staging_ids: Vec<usize> = (0..self.stagings.len()).collect();
            staging_ids.sort_by_key(|&si| self.stagings[si].owner);
            for si in staging_ids {
                let (doc_id, owner, local) = {
                    let s = &self.stagings[si];
                    (s.doc_id.clone(), s.owner, s.local_tick)
                };
                let doc = match self.docs.stagings.get(&doc_id) {
                    Some(d) => d,
                    None => continue,
                };
                for step in &doc.steps {
                    if step.at != local {
                        continue;
                    }
                    match &step.action {
                        StepDo::Play { target, state } => {
                            let t = if target == "self" {
                                owner
                            } else {
                                self.entity_index(target).unwrap_or(owner)
                            };
                            let changed = self.ents[t]
                                .anim
                                .as_ref()
                                .map(|m| m.state() != state.as_str())
                                .unwrap_or(false);
                            if changed {
                                self.enter_anim_state(t, state);
                            }
                        }
                        StepDo::HitboxOn {
                            collider, damage, ..
                        } => {
                            if let Some(hb) = self.entity_index(collider) {
                                let s = &mut self.stagings[si];
                                if !s.hitboxes.iter().any(|(e, _)| *e == hb) {
                                    s.hitboxes.push((hb, *damage));
                                }
                            }
                        }
                        StepDo::HitboxOff { collider, .. } => {
                            if let Some(hb) = self.entity_index(collider) {
                                self.stagings[si].hitboxes.retain(|(e, _)| *e != hb);
                            }
                        }
                        StepDo::Camera { keys } => {
                            self.stagings[si].camera_keys = Some(keys.clone());
                        }
                        StepDo::Spawn { target } => {
                            if let Some(t) = self.entity_index(target) {
                                self.ents[t].active = true;
                            }
                        }
                        StepDo::Despawn { target } => {
                            if let Some(t) = self.entity_index(target) {
                                self.ents[t].active = false;
                            }
                        }
                        StepDo::Event { name } => {
                            events.push(Event::Named {
                                tick,
                                name: name.clone(),
                            });
                        }
                        StepDo::Flag { name } => {
                            self.flags.insert(name.clone(), FlagVal::Bool(true));
                        }
                        StepDo::Unflag { name } => {
                            self.flags.remove(name);
                        }
                        StepDo::Hitstop { ticks } => {
                            // The freeze starts next tick (this
                            // tick's steps still fire in order);
                            // overlapping windows keep the
                            // longer remainder.
                            self.hitstop_left = self.hitstop_left.max(*ticks);
                        }
                    }
                }
                self.stagings[si].local_tick += 1;
            }
            // Retire finished stagings (their hitboxes go off
            // with them).
            let docs = self.docs;
            self.stagings.retain(|s| {
                docs.stagings
                    .get(&s.doc_id)
                    .map(|d| s.local_tick <= d.duration_ticks)
                    .unwrap_or(false)
            });
        }

        // -- Step 4: animation. Frozen under hitstop (§10).
        if !frozen {
            for i in 0..self.ents.len() {
                if !self.ents[i].active {
                    continue;
                }
                let triggers = self.ents[i].triggers.clone();
                let speed = self.ents[i].speed;
                let flags = self.flags.clone();
                let entered = match &mut self.ents[i].anim {
                    Some(m) => m.step(&triggers, speed, &flags),
                    None => None,
                };
                if let Some(state) = entered {
                    let staging = self
                        .anim_doc_of(i)
                        .and_then(|d| d.state(&state))
                        .and_then(|s| s.staging.clone());
                    if let Some(s) = staging {
                        self.start_staging(i, &s);
                    }
                }
            }
        }

        // -- Step 5: movement + collision (X, Z, Y).
        for i in 0..self.ents.len() {
            if !self.ents[i].active {
                continue;
            }
            let has_dynamic = self.scene.entities[i].components.iter().any(|c| {
                matches!(
                    c,
                    Component::Collider {
                        mode: ColliderMode::Dynamic,
                        ..
                    }
                )
            });
            if !has_dynamic {
                self.ents[i].speed = 0.0;
                continue;
            }
            let blockers = self.static_blockers(i);
            let start = self.entity_position(i);
            let mut pos = start;
            let desired = self.ents[i].desired;
            // Gravity accumulates into Y velocity off-ground.
            if !self.ents[i].grounded {
                self.ents[i].vy += self.scene.gravity * DT;
            }
            let vel = [desired[0], self.ents[i].vy, desired[1]];
            let mut grounded = false;
            for axis in [0usize, 2, 1] {
                let delta = vel[axis] * DT;
                if delta == 0.0 {
                    continue;
                }
                let local = self
                    .collider_aabb(i, ColliderMode::Dynamic)
                    .expect("dynamic collider present");
                let current = Aabb {
                    min: [
                        local.min[0] + (pos.x - start.x),
                        local.min[1] + (pos.y - start.y),
                        local.min[2] + (pos.z - start.z),
                    ],
                    max: [
                        local.max[0] + (pos.x - start.x),
                        local.max[1] + (pos.y - start.y),
                        local.max[2] + (pos.z - start.z),
                    ],
                };
                let (d, contact) = move_axis(&current, &blockers, axis, delta);
                match axis {
                    0 => pos.x += d,
                    1 => {
                        pos.y += d;
                        if contact && delta < 0.0 {
                            grounded = true;
                        }
                        if contact {
                            self.ents[i].vy = 0.0;
                        }
                    }
                    _ => pos.z += d,
                }
            }
            // Grounded also holds when resting exactly on a
            // surface: probe a hair below.
            if !grounded && self.ents[i].vy <= 0.0 {
                let local = self
                    .collider_aabb(i, ColliderMode::Dynamic)
                    .expect("dynamic collider present");
                let at_pos = Aabb {
                    min: [
                        local.min[0] + (pos.x - start.x),
                        local.min[1] + (pos.y - start.y),
                        local.min[2] + (pos.z - start.z),
                    ],
                    max: [
                        local.max[0] + (pos.x - start.x),
                        local.max[1] + (pos.y - start.y),
                        local.max[2] + (pos.z - start.z),
                    ],
                };
                let (_, contact) = move_axis(&at_pos, &blockers, 1, -1e-6);
                grounded = contact;
            }
            self.ents[i].grounded = grounded;
            let disp = [pos.x - start.x, pos.z - start.z];
            self.ents[i].speed = (disp[0] * disp[0] + disp[1] * disp[1]).sqrt() / DT;
            // Apply the displacement to the local transform
            // (actors are root entities in v1 scenes; a
            // parented dynamic entity moves in its parent's
            // frame — stated limit).
            self.ents[i].transform.t[0] += disp[0];
            self.ents[i].transform.t[1] += pos.y - start.y;
            self.ents[i].transform.t[2] += disp[1];
            // Face the movement direction (yaw only, instant).
            if disp[0].abs() > 1e-9 || disp[1].abs() > 1e-9 {
                let yaw = disp[0].atan2(disp[1]);
                let q = Quat::from_axis_angle(V3::new(0.0, 1.0, 0.0), yaw);
                self.ents[i].transform.r = [q.x, q.y, q.z, q.w];
            }
        }

        // -- Step 6: overlaps (hitbox×hurtbox, trigger×
        // dynamic), entity document order.
        let mut new_overlaps: Vec<(usize, usize)> = Vec::new();
        for t in 0..self.ents.len() {
            if !self.ents[t].active {
                continue;
            }
            let tbox = match self.collider_aabb(t, ColliderMode::Trigger) {
                Some(b) => b,
                None => continue,
            };
            for d in 0..self.ents.len() {
                if d == t || !self.ents[d].active {
                    continue;
                }
                let has_dynamic = self.scene.entities[d].components.iter().any(|c| {
                    matches!(
                        c,
                        Component::Collider {
                            mode: ColliderMode::Dynamic,
                            ..
                        }
                    )
                });
                if !has_dynamic {
                    continue;
                }
                if let Some(dbox) = self.collider_aabb(d, ColliderMode::Dynamic) {
                    if tbox.overlaps(&dbox) {
                        new_overlaps.push((t, d));
                        if !self.trigger_overlaps.contains(&(t, d)) {
                            events.push(Event::TriggerEnter {
                                tick,
                                trigger: self.entity_id(t).to_string(),
                                entity: self.entity_id(d).to_string(),
                            });
                        }
                    }
                }
            }
        }
        for (t, d) in &self.trigger_overlaps {
            if !new_overlaps.contains(&(*t, *d)) {
                events.push(Event::TriggerExit {
                    tick,
                    trigger: self.entity_id(*t).to_string(),
                    entity: self.entity_id(*d).to_string(),
                });
            }
        }
        self.trigger_overlaps = new_overlaps;

        // Hits: for each running staging's live hitboxes.
        let mut hits: Vec<(usize, usize, i64)> = Vec::new();
        for si in 0..self.stagings.len() {
            let owner_root = self.root_of(self.stagings[si].owner);
            let live = self.stagings[si].hitboxes.clone();
            for (hb, damage) in live {
                if !self.ents[hb].active {
                    continue;
                }
                let hb_root = self.root_of(hb);
                if hb_root != owner_root {
                    continue;
                }
                let hbox = match self.collider_aabb(hb, ColliderMode::Hitbox) {
                    Some(b) => b,
                    None => continue,
                };
                for t in 0..self.ents.len() {
                    if !self.ents[t].active || self.root_of(t) == owner_root {
                        continue;
                    }
                    if let Some(tbox) = self.collider_aabb(t, ColliderMode::Hurtbox) {
                        if hbox.overlaps(&tbox) && !self.stagings[si].fired_pairs.contains(&(hb, t))
                        {
                            self.stagings[si].fired_pairs.push((hb, t));
                            hits.push((self.stagings[si].owner, t, damage));
                        }
                    }
                }
            }
        }
        for (source, target, damage) in hits {
            events.push(Event::Hit {
                tick,
                source: self.entity_id(source).to_string(),
                target: self.entity_id(target).to_string(),
                damage,
            });
            self.pending_hits.push((source, target, damage));
        }

        // -- Step 7: camera.
        let mut staging_cam: Option<(Vec<crate::spec::CamKey>, usize, u32)> = None;
        for s in &self.stagings {
            if let Some(keys) = &s.camera_keys {
                staging_cam = Some((keys.clone(), s.owner, s.local_tick));
                break;
            }
        }
        if let Some((keys, owner, local)) = staging_cam {
            let pos = sample_cam_keys(&keys, local);
            let look_target = keys
                .iter()
                .rev()
                .find(|k| k.tick <= local)
                .map(|k| k.look_at.clone())
                .unwrap_or_else(|| "self".to_string());
            let look_idx = if look_target == "self" {
                owner
            } else {
                self.entity_index(&look_target).unwrap_or(owner)
            };
            let lp = self.entity_position(look_idx);
            self.camera.pos = V3::new(pos[0], pos[1], pos[2]);
            self.camera.look = V3::new(lp.x, lp.y + 1.0, lp.z);
        } else {
            let target = match &self.scene.camera {
                CameraSpec::Follow { target, .. } => {
                    self.entity_index(target).unwrap_or(self.player)
                }
                CameraSpec::Fixed { .. } => self.player,
            };
            let tp = self.entity_position(target);
            self.camera.step(&self.scene.camera, tp);
        }

        // -- Step 8: hash. A frozen tick spends one freeze
        // tick here, so the savestate hashed this tick
        // carries the remainder after this tick (§10).
        if frozen {
            self.hitstop_left -= 1;
        }
        self.tick += 1;
        self.last_hash = self.state_hash();
        Ok(events)
    }
}

fn sample_cam_keys(keys: &[crate::spec::CamKey], local: u32) -> [f64; 3] {
    if keys.is_empty() {
        return [0.0, 0.0, 0.0];
    }
    let mut prev = &keys[0];
    for k in keys {
        if k.tick <= local {
            prev = k;
        } else {
            let span = (k.tick - prev.tick) as f64;
            let t = if span > 0.0 {
                (local - prev.tick) as f64 / span
            } else {
                0.0
            };
            return [
                prev.pos[0] + (k.pos[0] - prev.pos[0]) * t,
                prev.pos[1] + (k.pos[1] - prev.pos[1]) * t,
                prev.pos[2] + (k.pos[2] - prev.pos[2]) * t,
            ];
        }
    }
    prev.pos
}
