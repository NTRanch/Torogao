//! Fixed-step deterministic puppet evaluation.
//!
//! The evaluator owns a parsed [`Puppet`] plus working state. Each
//! frame: `begin_frame` resets parameter values to their defaults
//! and clears the working state; the driver sets values with
//! `set_param`; `end_frame(dt)` applies every parameter (the
//! production apply-all route: no value, including exactly (0, 0),
//! is skipped), updates transforms, steps physics when the record
//! has physics nodes, then resets the working state and applies
//! everything a second time with the physics outputs written back
//! as parameter values.
//!
//! All iteration is in file order over vectors, so evaluation is
//! byte-reproducible across fresh processes.
//!
//! Visibility is driver state layered over the record, never
//! record state (the record's per-node `enabled` flag stays
//! unconsulted, as in the reference evaluation): a per-node
//! driver mask, default all-visible, plus the model's declared
//! swap groups, whose selector parameters choose exactly one
//! visible member per group. Effective visibility — mask AND
//! group selection AND every ancestor visible — is recomputed
//! from the frame's parameter values at each evaluation, so it
//! is a pure function of the frame's inputs: seeking to a frame
//! reproduces its draw lists exactly, unlike physics. The
//! driver mask itself persists across `begin_frame`, like
//! physics state; only `set_node_visible` changes it.
//!
//! Model-declared constraints (the estate `EXT_SECT` extension:
//! copy/ride and two-bone IK) run as one stateless pass after
//! every transform update — after the first apply, and again
//! after the physics write-back's second apply, so the pass's
//! result is authoritative for the frame and physics anchors
//! read constrained transforms. The pass is a pure function of
//! the frame's inputs (parameters, driver mask, model): no
//! state is carried between frames, so a fresh evaluator given
//! one frame's inputs reproduces that frame's matrices exactly
//! (seek-safety), which physics by design does not promise.
//! Part-set collections (the estate `EXT_SECT` extension
//! `ai.qompass.torogao.part-sets`) drive the swap groups they
//! claim inside the same visibility computation: the
//! collection's selector chooses the active set with the
//! swap-group selector's own value-to-member semantics, and
//! the set's selections replace those groups' member choices
//! for the frame. Groups no collection claims are untouched.
//!
//! Sprite bindings (the estate `EXT_SECT` extension
//! `ai.qompass.torogao.sprites`; contract in `crate::sprite`)
//! resolve at the same refresh: each binding's cell parameter's
//! x value selects the atlas cell for the frame, by the lumen
//! rule (round, clamp, non-finite or non-positive -> cell 0).
//! The selections are a pure function of the frame's parameter
//! values, read through `Evaluator::sprite_selections`.
//!
//! Weighted skinning (the estate `EXT_SECT` extension
//! `ai.qompass.torogao.skinning`; contract in `crate::skin`)
//! changes only `world_vertices` for skinned parts, blending
//! bind-space verts over the bones' post-constraint skin
//! matrices; bind inverses are captured once at construction
//! from the rest evaluation.
//!
//! Constraints apply in declaration order, each reading the
//! matrices the ones before it left; moving a node re-derives
//! its subtree's transforms from the working state, so a
//! constraint on a descendant takes final effect only when
//! declared after any constraint on its ancestors. A
//! constraint whose subject (a ride's rider, an IK chain's
//! joints) is not effectively visible in the frame's inputs is
//! a no-op for that frame: hidden parts do not solve, and
//! because a hidden node's subtree is hidden too, the skip is
//! invisible in the output.

use std::f32::consts::PI;
use std::ops::{Add, Mul, Sub};

use crate::error::RigError;
use crate::math::{Mat4, Quat, Vec2, Vec3};
use crate::model::{
    Binding, BindingKind, BindingValues, Constraint, IkTarget, InterpolateMode, NodeKind, Param,
    PhysicsNode, Puppet, TransformOffset,
};
use crate::reaction::{CHANNEL_COUNT, ReactionEngine, ReactionSignal, SignalExtractor};
use crate::skin::{blend_point, skin_matrix};
use crate::softbody::{FIXED_STEP, JointRest, NodeInfo, RegionState, SoftbodySim};
use crate::sprite::{SpriteSelection, select_cell};

/// One deform contribution on a part: per-vertex offsets pushed by
/// one parameter during the current apply pass.
struct DeformEntry {
    param: usize,
    offsets: Vec<Vec2>,
}

/// Per-frame working state, reset at frame start and again before
/// the physics second pass.
struct Working {
    rel: Vec<TransformOffset>,
    zsort: Vec<f32>,
    opacity: Vec<f32>,
    deforms: Vec<Vec<DeformEntry>>,
}

impl Working {
    fn new(model: &Puppet) -> Working {
        Working {
            rel: model.nodes.iter().map(|n| n.offset).collect(),
            zsort: model.nodes.iter().map(|n| n.zsort).collect(),
            opacity: model
                .nodes
                .iter()
                .map(|n| n.drawable().map_or(1.0, |d| d.opacity))
                .collect(),
            deforms: (0..model.nodes.len()).map(|_| Vec::new()).collect(),
        }
    }

    fn reset(&mut self, model: &Puppet) {
        for (i, node) in model.nodes.iter().enumerate() {
            self.rel[i] = node.offset;
            self.zsort[i] = node.zsort;
            self.opacity[i] = node.drawable().map_or(1.0, |d| d.opacity);
            self.deforms[i].clear();
        }
    }
}

/// Simulation state for one physics node.
#[derive(Clone, Copy)]
enum PhysicsState {
    Rigid { bob: Vec2, theta: f32, omega: f32 },
    Spring { pos: Vec2, vel: Vec2 },
}

impl PhysicsState {
    fn bob(&self) -> Vec2 {
        match self {
            PhysicsState::Rigid { bob, .. } => *bob,
            PhysicsState::Spring { pos, .. } => *pos,
        }
    }
}

/// A puppet under evaluation.
pub struct Evaluator {
    model: Puppet,
    values: Vec<Vec2>,
    working: Working,
    absolute: Vec<Mat4>,
    zsort_abs: Vec<f32>,
    physics: Vec<Option<PhysicsState>>,
    has_physics: bool,
    draw_root: Vec<usize>,
    draw_children: Vec<(usize, Vec<usize>)>,
    driver_mask: Vec<bool>,
    visible: Vec<bool>,
    /// The current frame's sprite cell selections, in binding
    /// declaration order. Recomputed from the frame's final
    /// parameter values at every visibility refresh, so it is a
    /// pure function of the frame's inputs. Empty for models
    /// without sprite bindings.
    sprite_selections: Vec<SpriteSelection>,
    /// Exclusive end of each node's subtree in the arena. The
    /// arena is pre-order, so a subtree is one contiguous
    /// range; the constraint pass uses it to re-derive a moved
    /// node's descendants.
    subtree_end: Vec<usize>,
    /// The softbody simulation, when the model declares a
    /// non-empty softbody system. Built once at construction
    /// from the rest pose; stepped in `end_frame` after the
    /// final constraint pass.
    softbody: Option<SoftbodySim>,
    /// The §9.3 hybrid reaction engine, when the model
    /// declares both a softbody system and a reaction block.
    /// Stepped once per softbody step from the sim's signal
    /// stream — but only once calibration has completed (F2:
    /// calibration is a contract of the evaluator, not a
    /// driver option; see [`Evaluator::calibrate_reaction`]).
    /// Before calibration the reaction output is the rest
    /// output (the all-zero frame). Its latest composed
    /// output is readable via [`Evaluator::reaction_output`];
    /// models without a reaction block never build one, so
    /// their evaluation is unchanged.
    reaction: Option<ReactionEngine>,
    /// Signal extraction state for the reaction engine
    /// (rest tips + the F2 calibration lifecycle), built
    /// with the sim.
    reaction_signals: Option<SignalExtractor>,
    /// Inverse bind matrices for the model's skinning bones,
    /// parallel to `SkinDecl::bones`: captured once at
    /// construction from the rest evaluation (defaults applied,
    /// post-constraint), so skinning is deterministic and
    /// seek-safe. Empty when the model declares no skinning.
    inv_bind: Vec<Mat4>,
    /// Whether the F2 calibration lifecycle has completed:
    /// the reaction engine steps live only when true.
    reaction_calibrated: bool,
    /// Reaction tick counter (one per softbody step).
    reaction_tick: usize,
    /// Impulse magnitude delivered at the latest softbody
    /// step (the reaction signal's event term).
    reaction_event_magnitude: f64,
    /// The reaction engine's latest composed output frame.
    reaction_output: Option<[f64; CHANNEL_COUNT]>,
}

impl Evaluator {
    /// Create an evaluator at the rest evaluation (defaults applied,
    /// transforms and draw lists computed).
    pub fn new(model: Puppet) -> Evaluator {
        let mut physics = Vec::with_capacity(model.nodes.len());
        let mut has_physics = false;
        for node in &model.nodes {
            match &node.kind {
                NodeKind::Physics(phys) => {
                    has_physics = true;
                    physics.push(Some(if phys.spring {
                        PhysicsState::Spring {
                            pos: Vec2::ZERO,
                            vel: Vec2::ZERO,
                        }
                    } else {
                        PhysicsState::Rigid {
                            bob: Vec2::ZERO,
                            theta: 0.0,
                            omega: 0.0,
                        }
                    }));
                }
                _ => physics.push(None),
            }
        }
        let mut subtree_end: Vec<usize> = (0..model.nodes.len()).map(|i| i + 1).collect();
        for index in (0..model.nodes.len()).rev() {
            if let Some(parent) = model.nodes[index].parent {
                if subtree_end[index] > subtree_end[parent] {
                    subtree_end[parent] = subtree_end[index];
                }
            }
        }
        let mut evaluator = Evaluator {
            values: model.params.iter().map(|p| p.defaults).collect(),
            working: Working::new(&model),
            absolute: vec![Mat4::IDENTITY; model.nodes.len()],
            zsort_abs: vec![0.0; model.nodes.len()],
            physics,
            has_physics,
            driver_mask: vec![true; model.nodes.len()],
            visible: vec![true; model.nodes.len()],
            sprite_selections: Vec::new(),
            subtree_end,
            model,
            draw_root: Vec::new(),
            draw_children: Vec::new(),
            inv_bind: Vec::new(),
            softbody: None,
            reaction: None,
            reaction_signals: None,
            reaction_calibrated: false,
            reaction_tick: 0,
            reaction_event_magnitude: 0.0,
            reaction_output: None,
        };
        evaluator.apply_all_params();
        evaluator.update_transforms();
        evaluator.apply_constraints();
        // Skinning bind pose: capture each declared bone's
        // inverse rest absolute matrix now — parameters at
        // defaults, post-constraint, no physics — exactly once.
        // A singular rest matrix (authored zero scale) falls
        // back to the identity inverse; see `crate::skin`.
        evaluator.inv_bind = match &evaluator.model.skin {
            Some(skin) => skin
                .bones
                .iter()
                .map(|&bone| evaluator.absolute[bone].inverse().unwrap_or(Mat4::IDENTITY))
                .collect(),
            None => Vec::new(),
        };
        // The softbody simulation seeds from the rest pose
        // (post-constraint, so its rest state is the pose the
        // frame pipeline actually starts from).
        evaluator.softbody = evaluator.build_softbody();
        let (reaction, reaction_signals) =
            match (&evaluator.softbody, evaluator.model.softbody.as_ref()) {
                (Some(sim), Some(decl)) => match &decl.reaction {
                    Some(reaction_decl) => (
                        Some(ReactionEngine::from_decl(
                            reaction_decl,
                            crate::reaction::RestBaseline::default(),
                        )),
                        Some(SignalExtractor::new(sim)),
                    ),
                    None => (None, None),
                },
                _ => (None, None),
            };
        evaluator.reaction = reaction;
        evaluator.reaction_signals = reaction_signals;
        evaluator.refresh_visibility();
        evaluator.refresh_sprites();
        evaluator.update_draw_lists();
        evaluator
    }

    /// Build the softbody simulation from the model's
    /// declaration and the current (rest) transforms, or `None`
    /// when the model declares no softbody system.
    fn build_softbody(&self) -> Option<SoftbodySim> {
        let decl = self.model.softbody.as_ref()?;
        if decl.is_empty() {
            return None;
        }
        let node_info: Vec<NodeInfo> = self
            .model
            .nodes
            .iter()
            .map(|n| NodeInfo {
                name: n.name.clone(),
                parent: n.parent,
                rest_translation: n.offset.translation,
            })
            .collect();
        let absolute = &self.absolute;
        let nodes = &self.model.nodes;
        Some(SoftbodySim::new(decl.clone(), &node_info, &|node| {
            JointRest {
                local_translation: nodes[node].offset.translation,
                local_rotation: Quat::from_euler_xyz(nodes[node].offset.rotation),
                world_position: absolute[node].translation3(),
                world_rotation: Quat::from_mat4(absolute[node]),
            }
        }))
    }

    /// The parsed record under evaluation.
    pub fn model(&self) -> &Puppet {
        &self.model
    }

    /// Start a frame: parameter values return to their defaults and
    /// the working state resets. Physics simulation state persists
    /// across frames by design.
    pub fn begin_frame(&mut self) {
        for (i, param) in self.model.params.iter().enumerate() {
            self.values[i] = param.defaults;
        }
        self.working.reset(&self.model);
    }

    /// Set a parameter value by name for the current frame.
    pub fn set_param(&mut self, name: &str, value: Vec2) -> Result<(), RigError> {
        let index = self
            .model
            .param_index(name)
            .ok_or_else(|| RigError::new("TRG-EVAL-001", format!("unknown parameter '{name}'")))?;
        self.values[index] = value;
        Ok(())
    }

    /// Set a parameter value by arena index.
    pub fn set_param_index(&mut self, index: usize, value: Vec2) {
        self.values[index] = value;
    }

    /// The current (driver-set or physics-written) value of a
    /// parameter by arena index.
    pub fn param_value(&self, index: usize) -> Vec2 {
        self.values[index]
    }

    /// The current frame's sprite cell selections, in binding
    /// declaration order (parallel to `model.sprites`). Empty
    /// for models without sprite bindings.
    pub fn sprite_selections(&self) -> &[SpriteSelection] {
        &self.sprite_selections
    }

    /// Recompute the sprite cell selections from the frame's
    /// final parameter values (the lumen selection rule in
    /// `crate::sprite::select_cell`). Runs at the same point as
    /// the visibility refresh, so a frame's selections, draw
    /// lists and visibility all describe the same inputs; no
    /// state is carried between frames, so seeking reproduces
    /// a frame's selections exactly.
    fn refresh_sprites(&mut self) {
        self.sprite_selections.clear();
        for binding in &self.model.sprites {
            let value = self.values[binding.cell_parameter].x;
            self.sprite_selections.push(SpriteSelection {
                node: binding.node,
                atlas: binding.atlas.clone(),
                cell: select_cell(value, binding.cells),
            });
        }
    }

    /// Finish a frame: apply parameters, update transforms, run
    /// the constraint pass, step physics (dt > 0), reset, write
    /// physics outputs back, apply again, and run the constraint
    /// pass a second time so its result is the frame's final
    /// word. `dt` is the frame step in seconds; the estate
    /// protocol uses a fixed 1/60.
    ///
    /// # Panics
    /// Panics when `dt` is negative; that is a driver contract
    /// violation, not record data.
    pub fn end_frame(&mut self, dt: f32) {
        assert!(dt >= 0.0, "end_frame dt must be non-negative, got {dt}");
        self.apply_all_params();
        self.update_transforms();
        self.apply_constraints();
        if self.has_physics && dt > 0.0 {
            let outputs = self.step_physics(dt);
            self.working.reset(&self.model);
            for (param_index, value) in outputs {
                self.values[param_index] = value;
            }
            self.apply_all_params();
            self.update_transforms();
            self.apply_constraints();
        }
        // Softbody stage: after the final constraint pass, the
        // same post-physics slot constraints occupy. The sim
        // steps against the posed matrices; its rotations are
        // written back into the absolute transforms (the IK
        // write-back mechanism) before visibility/draw refresh,
        // so downstream consumers see the simulated pose.
        if self.softbody.is_some() && dt > 0.0 {
            self.step_softbody(dt);
        }
        self.refresh_visibility();
        self.refresh_sprites();
        self.update_draw_lists();
    }

    /// Advance the softbody simulation for one frame: sync the
    /// active garment from the swap-group selections, step the
    /// fixed-step solver against the posed matrices, and write
    /// the simulated joint rotations back into the absolute
    /// transforms.
    fn step_softbody(&mut self, dt: f32) {
        // Garment sync: a bound garment is active while its
        // swap-group member is selected; otherwise the declared
        // default applies.
        let mut active: Option<usize> = None;
        if let Some(decl) = &self.model.softbody {
            for (index, garment) in decl.garments.iter().enumerate() {
                if let (Some(group), Some(member)) = (garment.swap_group, garment.member) {
                    let g = &self.model.swap_groups[group];
                    let selected = selected_member(
                        &self.model.params[g.selector],
                        self.values[g.selector],
                        g.members.len(),
                    );
                    if selected == member {
                        active = Some(index);
                        break;
                    }
                }
            }
            let active = active.or_else(|| decl.default_garment());
            if let Some(sim) = &mut self.softbody {
                sim.set_garment(active);
            }
        }
        let steps = (dt / FIXED_STEP).round().max(0.0) as u32;
        let outputs = {
            let Some(sim) = &mut self.softbody else {
                return;
            };
            for _ in 0..steps {
                sim.step(&self.absolute);
                if self.reaction.is_some() {
                    if !self.reaction_calibrated {
                        // F2 contract: no live reaction before
                        // calibration — the output is the rest
                        // output, and the tick does not advance.
                        self.reaction_output = Some([0.0; CHANNEL_COUNT]);
                        self.reaction_event_magnitude = 0.0;
                        continue;
                    }
                    let amplitude = crate::reaction::garment_amplitude_of(sim);
                    if let Some(extractor) = &mut self.reaction_signals {
                        extractor.set_garment_amplitude(amplitude);
                    }
                    let event_magnitude = self.reaction_event_magnitude;
                    // F4 production extraction: transport-
                    // compensated, against the FK tips of the
                    // same posed matrices the sim just stepped
                    // with (self.absolute is that pose).
                    let fk_tips = self
                        .model
                        .softbody
                        .as_ref()
                        .map(|decl| crate::reaction::fk_tips_of(decl, &self.absolute));
                    let signal: Option<ReactionSignal> = match (&self.reaction_signals, &fk_tips) {
                        (Some(extractor), Some(fk)) => {
                            Some(extractor.extract_with_fk_tips(sim, event_magnitude, false, fk))
                        }
                        _ => None,
                    };
                    let tick = self.reaction_tick;
                    let output = match (&mut self.reaction, signal) {
                        (Some(engine), Some(signal)) => Some(engine.step(tick, &signal)),
                        _ => None,
                    };
                    if let Some(output) = output {
                        self.reaction_output = Some(output);
                        self.reaction_tick += 1;
                        self.reaction_event_magnitude = 0.0;
                    }
                }
            }
            sim.joint_outputs().collect::<Vec<_>>()
        };
        for out in outputs {
            let node = out.node;
            let origin = self.absolute[node].translation3();
            let current = Quat::from_mat4(self.absolute[node]);
            let delta = out.world_rotation.compose(current.inverse());
            // Skip (numerically) identity deltas so untouched
            // nodes stay bitwise stable.
            let drift = delta.x.abs() + delta.y.abs() + delta.z.abs() + (delta.w - 1.0).abs();
            if drift > 1e-7 {
                let m = Mat4::from_translation(origin)
                    .mul_mat(delta.to_mat4())
                    .mul_mat(Mat4::from_translation(origin.mul(-1.0)))
                    .mul_mat(self.absolute[node]);
                self.absolute[node] = m;
                self.repropagate_subtree(node);
            }
        }
    }

    /// Queue an impulse event by profile name for delivery at
    /// the next softbody step: a velocity kick in the given
    /// world direction (m/s) through the profile's targets,
    /// plus its dent state. Unknown profiles and models without
    /// a softbody system refuse by name (TRG-EVAL-003).
    pub fn queue_impulse(
        &mut self,
        profile: &str,
        direction: Vec3,
        magnitude: f32,
    ) -> Result<(), RigError> {
        let Some(decl) = &self.model.softbody else {
            return Err(RigError::new(
                "TRG-EVAL-003",
                "model declares no softbody system",
            ));
        };
        let index = decl.profile_index(profile).ok_or_else(|| {
            RigError::new(
                "TRG-EVAL-003",
                format!("unknown impulse profile '{profile}'"),
            )
        })?;
        if let Some(sim) = &mut self.softbody {
            sim.queue_impulse(index, direction, magnitude);
        }
        self.reaction_event_magnitude = self.reaction_event_magnitude.max(f64::from(magnitude));
        Ok(())
    }

    /// A softbody region's runtime state (contact factor, dent)
    /// by region name, when the model declares the region.
    pub fn softbody_region_state(&self, region: &str) -> Option<RegionState> {
        let decl = self.model.softbody.as_ref()?;
        let index = decl.region_index(region)?;
        self.softbody.as_ref().map(|sim| sim.region_state(index))
    }

    /// The softbody simulation, when the model declares one.
    pub fn softbody(&self) -> Option<&SoftbodySim> {
        self.softbody.as_ref()
    }

    /// The §9.3 reaction engine's latest composed output
    /// frame (22 channels, [`crate::reaction::CHANNEL_NAMES`]
    /// order), when the model declares a reaction block and at
    /// least one softbody step has run.
    pub fn reaction_output(&self) -> Option<[f64; CHANNEL_COUNT]> {
        self.reaction_output
    }

    /// The reaction engine, when the model declares one.
    pub fn reaction(&self) -> Option<&ReactionEngine> {
        self.reaction.as_ref()
    }

    /// Calibrate the reaction layer (F2: one entry point,
    /// two halves of the same run). The signal-level half is
    /// the deadband calibration of record: `signals` is a
    /// no-event run the driver collected on this model, and
    /// [`crate::reaction::calibrate_rest`] takes its
    /// settled-window maxima as the engine baseline. The
    /// extractor half is driven HERE: this call steps the
    /// sim at the current pose for
    /// [`crate::reaction::CALIBRATION_TICKS`] no-event ticks,
    /// observing every tick, then freezes the extractor's
    /// per-region contact/depth baselines from the same
    /// settled window — one calibration run, one lifecycle,
    /// shared by the deadband and the contact test.
    ///
    /// Rebuilds the engine around the baseline (scheduled
    /// spine clips' state is reset) — calibration is a
    /// scene-setup act, done before the scene's first live
    /// reaction step; until it completes, the reaction
    /// output is the rest output. Returns the measured
    /// signal-level calibration, or `None` when the model
    /// declares no reaction block.
    pub fn calibrate_reaction(
        &mut self,
        signals: &[ReactionSignal],
    ) -> Option<crate::reaction::Calibration> {
        let decl = self.model.softbody.as_ref()?.reaction.as_ref()?;
        let calibration = crate::reaction::calibrate_rest(signals);
        self.reaction = Some(ReactionEngine::from_decl(decl, calibration.baseline));
        self.reaction_tick = 0;
        self.reaction_output = None;
        // The extractor's settle window, driven on the sim
        // this evaluator owns, at the pose it currently
        // holds (the rest pose at scene setup).
        if let (Some(sim), Some(extractor)) =
            (self.softbody.as_mut(), self.reaction_signals.as_mut())
        {
            let world = self.absolute.clone();
            for _ in 0..crate::reaction::CALIBRATION_TICKS {
                sim.step(&world);
                extractor.observe(sim);
            }
            extractor.finish_calibration();
        }
        self.reaction_calibrated = true;
        Some(calibration)
    }

    /// Whether the reaction layer's calibration lifecycle
    /// has completed (the engine steps live only then).
    pub fn reaction_calibrated(&self) -> bool {
        self.reaction_calibrated
    }

    /// The extractor's frozen per-region calibration (F2),
    /// once [`Evaluator::calibrate_reaction`] has run.
    pub fn reaction_extractor_calibration(&self) -> Option<crate::reaction::ExtractorCalibration> {
        self.reaction_signals.as_ref().and_then(|e| e.calibration())
    }

    /// The node's absolute matrix from the latest evaluation.
    pub fn absolute_matrix(&self, node: usize) -> Mat4 {
        self.absolute[node]
    }

    /// The node's accumulated z-sort from the latest evaluation.
    pub fn abs_zsort(&self, node: usize) -> f32 {
        self.zsort_abs[node]
    }

    /// The node's working opacity (base times opacity bindings).
    pub fn working_opacity(&self, node: usize) -> f32 {
        self.working.opacity[node]
    }

    /// The node's summed deform offsets for the current frame
    /// (zeros when the part carries no deform).
    pub fn combined_deform(&self, node: usize) -> Vec<Vec2> {
        let vertex_count = match &self.model.nodes[node].kind {
            NodeKind::Part(part) => part.mesh.verts.len(),
            _ => return Vec::new(),
        };
        let mut out = vec![Vec2::ZERO; vertex_count];
        for entry in &self.working.deforms[node] {
            for (i, offset) in entry.offsets.iter().enumerate() {
                out[i] = out[i].add(*offset);
            }
        }
        out
    }

    /// The captured inverse bind matrix for a skinning bone
    /// (bone node arena index), when the model declares
    /// skinning and the node is a declared bone.
    pub fn bind_inverse(&self, bone: usize) -> Option<Mat4> {
        let skin = self.model.skin.as_ref()?;
        let position = skin.bone_position(bone)?;
        self.inv_bind.get(position).copied()
    }

    /// The active set index of a part-set collection (arena
    /// index into `Puppet::part_sets`) for the current frame's
    /// parameter values: the collection's selector value mapped
    /// through the same value-to-member semantics as a
    /// swap-group selector. A one-set collection always selects
    /// set 0.
    pub fn active_part_set(&self, collection: usize) -> usize {
        let collection = &self.model.part_sets[collection];
        if collection.sets.len() <= 1 {
            return 0;
        }
        selected_member(
            &self.model.params[collection.selector],
            self.values[collection.selector],
            collection.sets.len(),
        )
    }

    /// Drive a part-set collection to a named set for the
    /// current frame: the clip bridge (Decision 23). A
    /// sampled part-set selection — `(collection, set)`
    /// names, as a motion-clip `part_set` channel emits —
    /// resolves against the model's declarations by name
    /// and is applied through the SAME selector state the
    /// collection's own selector parameter drives: the
    /// bridge writes the selector value at the named set's
    /// band centre, so `active_part_set` and
    /// `compute_visibility` read it back through the one
    /// application path (one path, two drivers). Unknown
    /// collection or set names refuse (TRG-EVAL-004) at
    /// bind time; no fallback set is ever substituted.
    pub fn set_part_set_selection(&mut self, collection: &str, set: &str) -> Result<(), RigError> {
        let (selector, value) = {
            let found = self
                .model
                .part_sets
                .iter()
                .find(|c| c.name == collection)
                .ok_or_else(|| {
                    RigError::new(
                        "TRG-EVAL-004",
                        format!("unknown part-set collection '{collection}'"),
                    )
                })?;
            let set_index = found
                .sets
                .iter()
                .position(|s| s.name == set)
                .ok_or_else(|| {
                    RigError::new(
                        "TRG-EVAL-004",
                        format!("part-set collection '{collection}' declares no set '{set}'"),
                    )
                })?;
            let param = &self.model.params[found.selector];
            let count = found.sets.len();
            let value = if count <= 1 {
                param.min.x
            } else {
                param.min.x + (param.max.x - param.min.x) * (set_index as f32 / (count - 1) as f32)
            };
            (found.selector, value)
        };
        let current = self.values[selector];
        self.values[selector] = Vec2::new(value, current.y);
        Ok(())
    }

    /// World-space vertices of a part: local verts plus combined
    /// deform, transformed by the absolute matrix. The authored mesh
    /// origin is not subtracted (the reference route's `offset`
    /// uniform is never set).
    ///
    /// Skinned parts (the model declares skinning and this part
    /// carries influences) take the skinning path instead: the
    /// part node's own absolute matrix is NOT applied — verts
    /// are authored in model/bind space and blended over the
    /// bones' final post-constraint skin matrices
    /// (`abs_bone · inv_bind_bone`); see `crate::skin`.
    pub fn world_vertices(&self, node: usize) -> Vec<Vec2> {
        let NodeKind::Part(part) = &self.model.nodes[node].kind else {
            return Vec::new();
        };
        let deform = self.combined_deform(node);
        if let Some(skin) = &self.model.skin {
            if let Some(part_skin) = skin.skin_for_part(node) {
                let skin_matrices: Vec<Mat4> = skin
                    .bones
                    .iter()
                    .enumerate()
                    .map(|(position, &bone)| {
                        skin_matrix(
                            self.absolute[bone],
                            self.inv_bind
                                .get(position)
                                .copied()
                                .unwrap_or(Mat4::IDENTITY),
                        )
                    })
                    .collect();
                return part
                    .mesh
                    .verts
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        blend_point(
                            &part_skin.influences[i],
                            &skin.bones,
                            &skin_matrices,
                            v.add(deform[i]),
                        )
                    })
                    .collect();
            }
        }
        let matrix = self.absolute[node];
        part.mesh
            .verts
            .iter()
            .enumerate()
            .map(|(i, v)| matrix.transform_point2(v.add(deform[i])))
            .collect()
    }

    /// Drawables outside any composite, in draw order (accumulated
    /// z-sort descending, stable for ties).
    pub fn draw_root(&self) -> &[usize] {
        &self.draw_root
    }

    /// Per-composite child draw lists, in draw order.
    pub fn draw_children(&self) -> &[(usize, Vec<usize>)] {
        &self.draw_children
    }

    /// Set the driver visibility mask for one node and rebuild
    /// the draw lists immediately, so a host poking a part sees
    /// the change without waiting for the next frame. The mask
    /// persists across `begin_frame`; it is host state, not
    /// frame state. Masking a non-drawable node (a group, a
    /// physics node) affects only its subtree: physics keeps
    /// stepping and writing its parameter either way.
    pub fn set_node_visible(&mut self, node: usize, visible: bool) {
        self.driver_mask[node] = visible;
        self.refresh_visibility();
        self.update_draw_lists();
    }

    /// Set the driver visibility mask for a node by name.
    pub fn set_node_visible_by_name(&mut self, name: &str, visible: bool) -> Result<(), RigError> {
        let index = self
            .model
            .node_index(name)
            .ok_or_else(|| RigError::new("TRG-EVAL-002", format!("unknown node '{name}'")))?;
        self.set_node_visible(index, visible);
        Ok(())
    }

    /// Effective visibility of a node from the latest
    /// evaluation: driver mask AND swap-group selection AND
    /// every ancestor visible. Draw lists contain exactly the
    /// drawables for which this is true, and the rasterizer
    /// consults it for mask sources, so a hidden part neither
    /// draws nor stamps mask coverage.
    pub fn node_visible(&self, node: usize) -> bool {
        self.visible[node]
    }

    /// Recompute effective visibility from the current
    /// parameter values and the driver mask. Runs in file
    /// order (parents precede children in the arena, so one
    /// pass resolves the ancestor rule).
    fn refresh_visibility(&mut self) {
        self.visible = self.compute_visibility();
    }

    /// Effective visibility as a pure function of the current
    /// parameter values and the driver mask: mask AND swap-group
    /// selection AND every ancestor visible. The constraint
    /// pass consults the same computation to decide which
    /// constraints are live for the frame's inputs.
    fn compute_visibility(&self) -> Vec<bool> {
        // Part-set override: a group claimed by a collection is
        // driven by the collection — its selector chooses the
        // active set (same value-to-member semantics as a
        // swap-group selector, via `active_part_set`'s rule),
        // and the set's selection for the group replaces the
        // group's own selector choice. Unclaimed groups keep
        // the swap-group behaviour exactly.
        let mut claimed_selected: Vec<Option<usize>> = vec![None; self.model.swap_groups.len()];
        for (index, collection) in self.model.part_sets.iter().enumerate() {
            let active = self.active_part_set(index);
            for &(group, position) in &collection.sets[active].selections {
                claimed_selected[group] = Some(position);
            }
        }
        let mut group_ok = vec![true; self.model.nodes.len()];
        for (group_index, group) in self.model.swap_groups.iter().enumerate() {
            let selected = claimed_selected[group_index].unwrap_or_else(|| {
                selected_member(
                    &self.model.params[group.selector],
                    self.values[group.selector],
                    group.members.len(),
                )
            });
            for (i, member) in group.members.iter().enumerate() {
                if i != selected {
                    if let Some(node) = member {
                        group_ok[*node] = false;
                    }
                }
            }
        }
        // Exactly-one-visible per group holds by construction:
        // every selection path above names exactly one member
        // position per group (the position of the declared
        // empty member selects no node, which is the group's
        // declared absent state, not a second visible member).
        debug_assert!(self.model.swap_groups.iter().all(|group| {
            let visible_members = group
                .members
                .iter()
                .filter(|member| member.is_some_and(|node| group_ok[node]))
                .count();
            visible_members <= 1
        }));
        let mut visible = vec![true; self.model.nodes.len()];
        for index in 0..self.model.nodes.len() {
            let parent = self.model.nodes[index].parent;
            let parent_ok = parent.is_none_or(|p| visible[p]);
            visible[index] = self.driver_mask[index] && group_ok[index] && parent_ok;
        }
        visible
    }

    /// The stateless constraint pass: apply the model's
    /// declared constraints, in declaration order, to the
    /// absolute matrices the latest transform update left.
    /// Pure in the frame's inputs — it reads parameters, the
    /// driver mask (through effective visibility), and the
    /// working state, and writes only absolute matrices — so
    /// re-running it on the same inputs reproduces the same
    /// matrices bit for bit. A model with no declarations
    /// returns immediately, which is what keeps every existing
    /// golden byte-identical.
    fn apply_constraints(&mut self) {
        if self.model.constraints.is_empty() {
            return;
        }
        let visible = self.compute_visibility();
        for index in 0..self.model.constraints.len() {
            match &self.model.constraints[index] {
                Constraint::Ride(ride) => {
                    let (node, source, translate, rotate, scale) = (
                        ride.node,
                        ride.source,
                        ride.translate,
                        ride.rotate,
                        ride.scale,
                    );
                    if visible[node] {
                        self.apply_ride(node, source, translate, rotate, scale);
                    }
                }
                Constraint::Ik(ik) => {
                    let (root, mid, end, target, pole) =
                        (ik.root, ik.mid, ik.end, ik.target, ik.pole);
                    if visible[root] && visible[mid] && visible[end] {
                        self.apply_ik(root, mid, end, target, pole);
                    }
                }
            }
        }
    }

    /// One ride: move `node`'s absolute matrix toward
    /// `source`'s, per component. The all-ones mix copies the
    /// source's matrix bitwise (the reference workload's full
    /// copy, exact under any content). A partial mix decomposes
    /// both matrices into planar parts (translation, Z-plane
    /// rotation angle, XY scale), mixes those, and recomposes a
    /// planar T·R·S matrix — exact for the planar content the
    /// puppet medium authors; a collapsed source or rider
    /// (zero X scale) keeps the rider's own angle, as the
    /// angle is unresolvable there. The rider's subtree is
    /// re-derived afterwards.
    fn apply_ride(&mut self, node: usize, source: usize, translate: f32, rotate: f32, scale: f32) {
        let source_abs = self.absolute[source];
        let adjusted = if translate == 1.0 && rotate == 1.0 && scale == 1.0 {
            source_abs
        } else {
            let current = planar_parts(self.absolute[node]);
            let target = planar_parts(source_abs);
            let theta = if current.scale.x == 0.0 || target.scale.x == 0.0 {
                current.theta
            } else {
                current.theta + wrap_angle(target.theta - current.theta) * rotate
            };
            planar_compose(
                Vec3::new(
                    lerp(current.translation.x, target.translation.x, translate),
                    lerp(current.translation.y, target.translation.y, translate),
                    lerp(current.translation.z, target.translation.z, translate),
                ),
                theta,
                Vec2::new(
                    lerp(current.scale.x, target.scale.x, scale),
                    lerp(current.scale.y, target.scale.y, scale),
                ),
            )
        };
        self.absolute[node] = adjusted;
        self.repropagate_subtree(node);
    }

    /// One two-bone IK chain, solved analytically in the model
    /// plane. Bone lengths are the evaluated distances between
    /// joint origins this frame, so parameter-driven joint
    /// motion is honoured. The reach distance clamps to
    /// [|L1−L2|, L1+L2] (full extension beyond reach, maximal
    /// fold inside it); the mid joint lands on the pole's side
    /// of the root→target line by the law of cosines. Each bone
    /// is then aimed by a rigid Z rotation about its joint
    /// origin, which preserves every other component of the
    /// chain's transforms. Defined degenerate behaviour, all
    /// total (no panics, no NaNs): a zero evaluated bone
    /// length, a non-finite target, or a target coincident
    /// with the root leaves the chain exactly as evaluated.
    fn apply_ik(&mut self, root: usize, mid: usize, end: usize, target: IkTarget, pole: Vec2) {
        const EPS: f32 = 1e-6;
        let p0 = self.absolute[root].translation2();
        let p1 = self.absolute[mid].translation2();
        let p2 = self.absolute[end].translation2();
        let l1 = p0.distance(p1);
        let l2 = p1.distance(p2);
        if l1 < EPS || l2 < EPS {
            return;
        }
        let target_pos = match target {
            IkTarget::Param(param) => {
                let range = &self.model.params[param];
                let raw = self.values[param];
                Vec2::new(
                    clamp_range(raw.x, range.min.x, range.max.x),
                    clamp_range(raw.y, range.min.y, range.max.y),
                )
            }
            IkTarget::Node(node) => self.absolute[node].translation2(),
        };
        if !target_pos.x.is_finite() || !target_pos.y.is_finite() {
            return;
        }
        let to_target = target_pos.sub(p0);
        let dist_raw = to_target.length();
        if dist_raw < EPS {
            return;
        }
        let dir = to_target.mul(1.0 / dist_raw);
        let dist = dist_raw.clamp((l1 - l2).abs(), l1 + l2);
        if dist < EPS {
            return;
        }
        let a = (l1 * l1 - l2 * l2 + dist * dist) / (2.0 * dist);
        let h = (l1 * l1 - a * a).max(0.0).sqrt();
        // Counterclockwise perpendicular of the chain direction,
        // flipped onto the pole's side. A pole parallel to the
        // chain direction has no side to give: the
        // counterclockwise perpendicular stands, as specified.
        let mut perp = Vec2::new(-dir.y, dir.x);
        if perp.x * pole.x + perp.y * pole.y < 0.0 {
            perp = perp.mul(-1.0);
        }
        let mid_target = p0.add(dir.mul(a)).add(perp.mul(h));
        let clamped_target = p0.add(dir.mul(dist));
        let delta1 = wrap_angle(
            (mid_target.y - p0.y).atan2(mid_target.x - p0.x) - (p1.y - p0.y).atan2(p1.x - p0.x),
        );
        if delta1 != 0.0 {
            self.absolute[root] = rotate_about_z(p0, delta1).mul_mat(self.absolute[root]);
            self.repropagate_subtree(root);
        }
        // The root rotation moved both downstream joints; re-read
        // them before aiming the second bone.
        let p1_now = self.absolute[mid].translation2();
        let p2_now = self.absolute[end].translation2();
        let delta2 = wrap_angle(
            (clamped_target.y - p1_now.y).atan2(clamped_target.x - p1_now.x)
                - (p2_now.y - p1_now.y).atan2(p2_now.x - p1_now.x),
        );
        if delta2 != 0.0 {
            self.absolute[mid] = rotate_about_z(p1_now, delta2).mul_mat(self.absolute[mid]);
            self.repropagate_subtree(mid);
        }
    }

    /// Re-derive the absolute matrices of `node`'s descendants
    /// from the working state after a constraint moved `node`
    /// itself, using the transform update's own base rule
    /// (root-locked nodes base on the root's absolute, the rest
    /// on their parent's). Z-sort accumulation does not depend
    /// on matrices and is not touched.
    fn repropagate_subtree(&mut self, node: usize) {
        let end = self.subtree_end[node];
        for index in (node + 1)..end {
            let relative = self.working.rel[index].to_matrix();
            let base = if self.model.nodes[index].lock_to_root {
                self.absolute[0]
            } else {
                let parent = self.model.nodes[index]
                    .parent
                    .expect("non-root node has a parent");
                self.absolute[parent]
            };
            self.absolute[index] = base.mul_mat(relative);
        }
    }

    fn apply_all_params(&mut self) {
        for index in 0..self.model.params.len() {
            apply_param(&self.model, &mut self.working, index, self.values[index]);
        }
    }

    fn update_transforms(&mut self) {
        for index in 0..self.model.nodes.len() {
            let node = &self.model.nodes[index];
            let relative = self.working.rel[index].to_matrix();
            let (base_matrix, base_zsort) = if index == 0 {
                (Mat4::IDENTITY, 0.0)
            } else if node.lock_to_root {
                (self.absolute[0], self.zsort_abs[0])
            } else {
                let parent = node.parent.expect("non-root node has a parent");
                (self.absolute[parent], self.zsort_abs[parent])
            };
            self.absolute[index] = base_matrix.mul_mat(relative);
            self.zsort_abs[index] = base_zsort + self.working.zsort[index];
        }
    }

    fn update_draw_lists(&mut self) {
        let mut root: Vec<usize> = Vec::new();
        let mut children: Vec<(usize, Vec<usize>)> = Vec::new();
        for (index, node) in self.model.nodes.iter().enumerate() {
            if !node.is_drawable() {
                continue;
            }
            if !self.visible[index] {
                continue;
            }
            match nearest_composite_ancestor(&self.model, index) {
                None => root.push(index),
                Some(comp) => {
                    if let Some((_, list)) = children.iter_mut().find(|(c, _)| *c == comp) {
                        list.push(index);
                    } else {
                        children.push((comp, vec![index]));
                    }
                }
            }
        }
        let zsort = &self.zsort_abs;
        root.sort_by(|a, b| zsort[*b].total_cmp(&zsort[*a]));
        for (_, list) in &mut children {
            list.sort_by(|a, b| zsort[*b].total_cmp(&zsort[*a]));
        }
        self.draw_root = root;
        self.draw_children = children;
    }

    /// Step every physics node once for this frame; returns the
    /// (parameter index, value) outputs in node file order.
    fn step_physics(&mut self, dt: f32) -> Vec<(usize, Vec2)> {
        let mut outputs = Vec::new();
        for index in 0..self.model.nodes.len() {
            let NodeKind::Physics(phys) = &self.model.nodes[index].kind else {
                continue;
            };
            let phys = *phys;
            let anchor = if phys.local_only {
                self.working.rel[index].translation.xy()
            } else {
                self.absolute[index].transform_point2(Vec2::ZERO)
            };
            let state = self.physics[index].as_mut().expect("physics state exists");
            // Substep structure mirrors the reference: steps of at
            // most 0.01 s, the remainder decremented by 0.01 per
            // step, dt clamped to 10 s. (The reference also advances
            // a per-node clock its eval functions ignore.)
            let mut remaining = dt.min(10.0);
            while remaining > 0.0 {
                let step = remaining.min(0.01);
                tick_physics(state, &phys, &self.model, anchor, step);
                remaining -= 0.01;
            }
            let value = physics_output(*state, &phys, anchor, self.absolute[index]);
            outputs.push((phys.param, value));
        }
        outputs
    }
}

/// The nearest strict ancestor that is a composite, if any.
fn nearest_composite_ancestor(model: &Puppet, mut index: usize) -> Option<usize> {
    while let Some(parent) = model.nodes[index].parent {
        if matches!(model.nodes[parent].kind, NodeKind::Composite(_)) {
            return Some(parent);
        }
        index = parent;
    }
    None
}

/// The member a swap-group selector value chooses. The value
/// is clamped to the parameter's range, normalized across it,
/// and mapped to the nearest member index: a value exactly
/// halfway between two members selects the higher one
/// (round-half-up). A non-finite value selects member 0. Pure
/// and total — no input panics, no NaN escapes. With the usual
/// authoring (range [0, n-1], stepped integer keys) the mapping
/// is the identity on member indices.
fn selected_member(param: &Param, raw_value: Vec2, member_count: usize) -> usize {
    debug_assert!(member_count >= 2);
    let (min, max) = (param.min.x, param.max.x);
    let value = if raw_value.x.is_finite() {
        raw_value.x
    } else {
        min
    };
    let value = clamp_range(value, min, max);
    if max == min || member_count <= 1 {
        return 0;
    }
    let t = (value - min) / (max - min);
    let scaled = t * (member_count - 1) as f32;
    let index = (scaled + 0.5).floor();
    if index <= 0.0 {
        0
    } else if index >= (member_count - 1) as f32 {
        member_count - 1
    } else {
        index as usize
    }
}

/// Clamp with a possibly inverted authored range (falls back to the
/// range minimum instead of panicking, as `f32::clamp` would).
fn clamp_range(value: f32, min: f32, max: f32) -> f32 {
    if min <= max {
        value.clamp(min, max)
    } else {
        min
    }
}

/// Linear interpolation; the ride's per-component mix.
fn lerp(a: f32, b: f32, w: f32) -> f32 {
    a + (b - a) * w
}

/// Wrap an angle to (−π, π], so a ride's rotation mix and the
/// IK bone aims always take the short way around.
fn wrap_angle(angle: f32) -> f32 {
    angle.sin().atan2(angle.cos())
}

/// A rigid rotation about a pivot point in the model plane,
/// as a matrix: `T(pivot) · Rz(angle) · T(−pivot)`.
fn rotate_about_z(pivot: Vec2, angle: f32) -> Mat4 {
    Mat4::from_translation(Vec3::new(pivot.x, pivot.y, 0.0))
        .mul_mat(Mat4::from_euler_xyz(Vec3::new(0.0, 0.0, angle)))
        .mul_mat(Mat4::from_translation(Vec3::new(-pivot.x, -pivot.y, 0.0)))
}

/// The planar parts of an absolute matrix, for the ride's
/// per-component mix: the translation column, the Z-plane
/// rotation angle of the X axis, and the XY scale recovered as
/// (length of the X-axis image, signed determinant over that
/// length) — the exact inverse of [`planar_compose`] for
/// shear-free content, and a defined reading (the X axis's
/// angle and stretch) for anything else. A collapsed X axis
/// (zero length) reports angle 0 and takes the Y scale from
/// the Y-axis image's length.
struct PlanarParts {
    translation: Vec3,
    theta: f32,
    scale: Vec2,
}

fn planar_parts(m: Mat4) -> PlanarParts {
    let c = &m.cols;
    let (ux, uy) = (c[0][0], c[0][1]);
    let sx = (ux * ux + uy * uy).sqrt();
    let theta = if sx > 0.0 { uy.atan2(ux) } else { 0.0 };
    let det = c[0][0] * c[1][1] - c[0][1] * c[1][0];
    let sy = if sx > 0.0 {
        det / sx
    } else {
        (c[1][0] * c[1][0] + c[1][1] * c[1][1]).sqrt()
    };
    PlanarParts {
        translation: Vec3::new(c[3][0], c[3][1], c[3][2]),
        theta,
        scale: Vec2::new(sx, sy),
    }
}

/// Recompose planar parts into a matrix: `T · Rz(θ) · S`.
fn planar_compose(translation: Vec3, theta: f32, scale: Vec2) -> Mat4 {
    Mat4::from_translation(translation)
        .mul_mat(Mat4::from_euler_xyz(Vec3::new(0.0, 0.0, theta)))
        .mul_mat(Mat4::from_scale_xy(scale))
}

/// Apply one parameter (already-resolved current value) to the
/// working state.
fn apply_param(model: &Puppet, working: &mut Working, param_index: usize, raw_value: Vec2) {
    let param = &model.params[param_index];
    let value = Vec2::new(
        clamp_range(raw_value.x, param.min.x, param.max.x),
        clamp_range(raw_value.y, param.min.y, param.max.y),
    );
    for binding in &param.bindings {
        apply_binding(working, param, param_index, binding, value);
    }
}

/// Apply one binding at a (clamped) parameter value.
fn apply_binding(
    working: &mut Working,
    param: &Param,
    param_index: usize,
    binding: &Binding,
    value: Vec2,
) {
    let node = binding.node;
    match binding.kind {
        BindingKind::ZSort => {
            working.zsort[node] += scalar_at(param, binding, value);
        }
        BindingKind::Translate => {
            let v = vector_at(param, binding, value);
            working.rel[node].translation.x += v.x;
            working.rel[node].translation.y += v.y;
        }
        BindingKind::TranslateX => {
            working.rel[node].translation.x += scalar_at(param, binding, value);
        }
        BindingKind::TranslateY => {
            working.rel[node].translation.y += scalar_at(param, binding, value);
        }
        BindingKind::Scale => {
            let v = vector_at(param, binding, value);
            let scale = working.rel[node].scale;
            working.rel[node].scale = scale.mul_vec(v);
        }
        BindingKind::ScaleX => {
            working.rel[node].scale.x *= scalar_at(param, binding, value);
        }
        BindingKind::ScaleY => {
            working.rel[node].scale.y *= scalar_at(param, binding, value);
        }
        BindingKind::RotateX => {
            working.rel[node].rotation.x += scalar_at(param, binding, value);
        }
        BindingKind::RotateY => {
            working.rel[node].rotation.y += scalar_at(param, binding, value);
        }
        BindingKind::RotateZ => {
            working.rel[node].rotation.z += scalar_at(param, binding, value);
        }
        BindingKind::Opacity => {
            working.opacity[node] *= scalar_at(param, binding, value);
        }
        BindingKind::Deform => {
            let offsets = deform_at(param, binding, value);
            // Multiple bindings from one parameter onto one node sum
            // (deform is additive by design); the reference route's
            // deform stack would reject the duplicate source, a case
            // the corpus does not contain.
            if let Some(entry) = working.deforms[node]
                .iter_mut()
                .find(|e| e.param == param_index)
            {
                for (i, offset) in offsets.iter().enumerate() {
                    entry.offsets[i] = entry.offsets[i].add(*offset);
                }
            } else {
                working.deforms[node].push(DeformEntry {
                    param: param_index,
                    offsets,
                });
            }
        }
    }
}

/// The four grid corners and their weights for a parameter value:
/// bilinear for Linear, a single corner for Nearest.
struct GridSample {
    corners: [(usize, usize); 4],
    weights: [f32; 4],
}

fn grid_sample(param: &Param, mode: InterpolateMode, value: Vec2) -> GridSample {
    let normed = Vec2::new(
        normed_component(value.x, param.min.x, param.max.x),
        normed_component(value.y, param.min.y, param.max.y),
    );
    let (x_beg, x_end, tx) = axis_sample(&param.axis_points[0], normed.x, mode);
    let (y_beg, y_end, ty) = axis_sample(&param.axis_points[1], normed.y, mode);
    match mode {
        InterpolateMode::Linear => GridSample {
            corners: [
                (x_beg, y_beg),
                (x_end, y_beg),
                (x_beg, y_end),
                (x_end, y_end),
            ],
            weights: [
                (1.0 - tx) * (1.0 - ty),
                tx * (1.0 - ty),
                (1.0 - tx) * ty,
                tx * ty,
            ],
        },
        InterpolateMode::Nearest => GridSample {
            corners: [
                (x_beg, y_beg),
                (x_beg, y_beg),
                (x_beg, y_beg),
                (x_beg, y_beg),
            ],
            weights: [1.0, 0.0, 0.0, 0.0],
        },
    }
}

/// Normalize a value into [0, 1] across [min, max]; a degenerate
/// range normalizes to 0.
fn normed_component(value: f32, min: f32, max: f32) -> f32 {
    if max == min {
        0.0
    } else {
        (value - min) / (max - min)
    }
}

/// Interval selection on one axis: returns (beg, end, t) for Linear
/// or (pick, pick, 0) for Nearest.
fn axis_sample(points: &[f32], value: f32, mode: InterpolateMode) -> (usize, usize, f32) {
    if points.len() <= 1 {
        return (0, 0, 0.0);
    }
    let (beg, end) = axis_interval(points, value);
    match mode {
        InterpolateMode::Linear => {
            let lo = points[beg];
            let hi = points[end];
            let t = if hi == lo {
                0.0
            } else {
                (value.clamp(lo, hi) - lo) / (hi - lo)
            };
            (beg, end, t)
        }
        InterpolateMode::Nearest => {
            let pick = if value - points[beg] <= points[end] - value {
                beg
            } else {
                end
            };
            (pick, pick, 0.0)
        }
    }
}

/// The axis interval containing `value`: exact hits at the last
/// point use the final interval; values below the first point use
/// the first interval.
fn axis_interval(points: &[f32], value: f32) -> (usize, usize) {
    let last = points.len() - 1;
    match points.binary_search_by(|p| p.total_cmp(&value)) {
        Ok(i) if i >= last => (last - 1, last),
        Ok(i) => (i, i + 1),
        Err(0) => (0, 1),
        Err(i) if i >= points.len() => (last - 1, last),
        Err(i) => (i - 1, i),
    }
}

/// Interpolated scalar cell value.
fn scalar_at(param: &Param, binding: &Binding, value: Vec2) -> f32 {
    let BindingValues::Scalars(grid) = &binding.values else {
        return 0.0;
    };
    let sample = grid_sample(param, binding.interpolate, value);
    let mut out = 0.0f32;
    for (k, (cx, cy)) in sample.corners.iter().enumerate() {
        out += grid[*cx][*cy] * sample.weights[k];
    }
    out
}

/// Interpolated vector cell value.
fn vector_at(param: &Param, binding: &Binding, value: Vec2) -> Vec2 {
    let BindingValues::Vectors(grid) = &binding.values else {
        return Vec2::ZERO;
    };
    let sample = grid_sample(param, binding.interpolate, value);
    let mut out = Vec2::ZERO;
    for (k, (cx, cy)) in sample.corners.iter().enumerate() {
        out = out.add(grid[*cx][*cy].mul(sample.weights[k]));
    }
    out
}

/// Interpolated per-vertex deform offsets: the four corner cells
/// accumulate weighted, per vertex.
fn deform_at(param: &Param, binding: &Binding, value: Vec2) -> Vec<Vec2> {
    let BindingValues::Deforms(grid) = &binding.values else {
        return Vec::new();
    };
    let sample = grid_sample(param, binding.interpolate, value);
    let vertex_count = grid[sample.corners[0].0][sample.corners[0].1].len();
    let mut out = vec![Vec2::ZERO; vertex_count];
    for (k, (cx, cy)) in sample.corners.iter().enumerate() {
        let weight = sample.weights[k];
        if weight == 0.0 {
            continue;
        }
        for (i, offset) in grid[*cx][*cy].iter().enumerate() {
            out[i] = out[i].add(offset.mul(weight));
        }
    }
    out
}

/// Advance one physics node by one substep (at most 0.01 s by the
/// caller's loop, with the final substep taking the remainder).
fn tick_physics(
    state: &mut PhysicsState,
    phys: &PhysicsNode,
    model: &Puppet,
    anchor: Vec2,
    step: f32,
) {
    match state {
        PhysicsState::Rigid { bob, theta, omega } => {
            let d_bob = bob.sub(anchor);
            *theta = (-d_bob.x).atan2(d_bob.y);
            let g = phys.gravity * model.pixels_per_meter * model.gravity;
            let r = phys.length;
            let crit_damp = 2.0 * (g / r).sqrt();
            let vars = rk4([*theta, *omega], step, |v| {
                [
                    v[1],
                    -(g / r) * v[0].sin() - v[1] * phys.angle_damping * crit_damp,
                ]
            });
            *theta = vars[0];
            *omega = vars[1];
            *bob = anchor.add(Vec2::new(-theta.sin(), theta.cos()).mul(r));
        }
        PhysicsState::Spring { pos, vel } => {
            let vars = rk4([pos.x, pos.y, vel.x, vel.y], step, |v| {
                spring_derivatives(v, phys, model, anchor)
            });
            *pos = Vec2::new(vars[0], vars[1]);
            *vel = Vec2::new(vars[2], vars[3]);
        }
    }
}

/// Spring-pendulum derivatives for state [pos.x, pos.y, vel.x,
/// vel.y], returning [vel.x, vel.y, acc.x, acc.y]. The damping
/// back-rotation deliberately reproduces the reference formula
/// verbatim, including its use of the un-damped rotated velocity in
/// the x component.
fn spring_derivatives(
    vars: [f32; 4],
    phys: &PhysicsNode,
    model: &Puppet,
    anchor: Vec2,
) -> [f32; 4] {
    let bob_pos = Vec2::new(vars[0], vars[1]);
    let bob_vel = Vec2::new(vars[2], vars[3]);
    let spring_ksqrt = phys.frequency * 2.0 * PI;
    let spring_k = spring_ksqrt * spring_ksqrt;
    let g = phys.gravity * model.pixels_per_meter * model.gravity;
    let rest_length = phys.length - g / spring_k;
    let off_pos = bob_pos.sub(anchor);
    let off_norm = off_pos.normalize();
    let crit_damp_angle = 2.0 * (g / phys.length).sqrt();
    let crit_damp_length = 2.0 * spring_ksqrt;
    let dist = anchor.distance(bob_pos).abs();
    let force = Vec2::new(0.0, g).sub(off_norm.mul((dist - rest_length) * spring_k));
    let d_bob_rot = Vec2::new(
        bob_vel.x * off_norm.y + bob_vel.y * off_norm.x,
        bob_vel.y * off_norm.y - bob_vel.x * off_norm.x,
    );
    let dd_bob_rot = Vec2::new(
        -d_bob_rot.x * phys.angle_damping * crit_damp_angle,
        -d_bob_rot.y * phys.length_damping * crit_damp_length,
    );
    let dd_bob_damping = Vec2::new(
        dd_bob_rot.x * off_norm.y - d_bob_rot.y * off_norm.x,
        dd_bob_rot.y * off_norm.y + d_bob_rot.x * off_norm.x,
    );
    let acc = force.add(dd_bob_damping);
    [bob_vel.x, bob_vel.y, acc.x, acc.y]
}

/// Map a finished physics state onto its parameter value.
fn physics_output(state: PhysicsState, phys: &PhysicsNode, anchor: Vec2, absolute: Mat4) -> Vec2 {
    let bob = state.bob();
    let local_pos = if phys.local_only {
        bob
    } else {
        let inverse = absolute.inverse().unwrap_or(Mat4::IDENTITY);
        let out = inverse.transform_vec4([bob.x, bob.y, 0.0, 1.0]);
        Vec2::new(out[0], out[1])
    };
    let local_angle = local_pos.normalize();
    let relative_length = bob.distance(anchor) / phys.length;
    let value = match phys.map_mode {
        crate::model::PhysicsMapMode::AngleLength => {
            Vec2::new((-local_angle.x).atan2(local_angle.y) / PI, relative_length)
        }
        crate::model::PhysicsMapMode::LengthAngle => {
            Vec2::new(relative_length, (-local_angle.x).atan2(local_angle.y) / PI)
        }
        crate::model::PhysicsMapMode::Xy => {
            let base = local_angle.mul(relative_length).sub(Vec2::new(0.0, 1.0));
            Vec2::new(base.x, -base.y)
        }
        crate::model::PhysicsMapMode::Yx => {
            let base = local_angle.mul(relative_length).sub(Vec2::new(0.0, 1.0));
            let xy = Vec2::new(base.x, -base.y);
            Vec2::new(xy.y, xy.x)
        }
    };
    value.mul_vec(phys.output_scale)
}

/// Classic RK4 over an f32 state vector, with the reference
/// integrator's failure behavior: if any combined component is
/// non-finite, the whole step reverts to the pre-step state.
fn rk4<const N: usize>(curs: [f32; N], h: f32, deriv: impl Fn([f32; N]) -> [f32; N]) -> [f32; N] {
    let k1 = deriv(curs);
    let stage2 = std::array::from_fn(|i| curs[i] + h * k1[i] / 2.0);
    let k2 = deriv(stage2);
    let stage3 = std::array::from_fn(|i| curs[i] + h * k2[i] / 2.0);
    let k3 = deriv(stage3);
    let stage4 = std::array::from_fn(|i| curs[i] + h * k3[i]);
    let k4 = deriv(stage4);
    let mut out = [0.0f32; N];
    for i in 0..N {
        out[i] = curs[i] + h * (k1[i] + 2.0 * k2[i] + 2.0 * k3[i] + k4[i]) / 6.0;
        if !out[i].is_finite() {
            return curs;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Binding, BindingKind, BindingValues, InterpolateMode, Param};

    fn scalar_param(axis: Vec<f32>, grid: Vec<Vec<f32>>) -> Param {
        Param {
            uuid: 1,
            name: "P".to_owned(),
            is_vec2: false,
            min: Vec2::new(0.0, 0.0),
            max: Vec2::new(1.0, 0.0),
            defaults: Vec2::ZERO,
            axis_points: [axis, vec![0.0]],
            bindings: vec![Binding {
                node: 0,
                kind: BindingKind::ZSort,
                interpolate: InterpolateMode::Linear,
                values: BindingValues::Scalars(grid),
                is_set: Vec::new(),
            }],
        }
    }

    #[test]
    fn axis_interval_exact_last_point_uses_final_interval() {
        let points = [0.0, 0.5, 1.0];
        assert_eq!(axis_interval(&points, 1.0), (1, 2));
        assert_eq!(axis_interval(&points, 0.5), (1, 2));
        assert_eq!(axis_interval(&points, 0.0), (0, 1));
        assert_eq!(axis_interval(&points, -0.25), (0, 1));
        assert_eq!(axis_interval(&points, 1.25), (1, 2));
        assert_eq!(axis_interval(&points, 0.25), (0, 1));
    }

    #[test]
    fn apply_all_at_zero_still_moves_the_node() {
        // The estate ruling (D-869): a parameter at exactly (0, 0)
        // applies like any other value. A param whose (0, 0) grid
        // cell is non-zero must move its target at the default.
        let param = scalar_param(vec![0.0, 1.0], vec![vec![3.0], vec![7.0]]);
        let model = Puppet {
            name: None,
            version: String::new(),
            pixels_per_meter: 100.0,
            gravity: 1.0,
            nodes: vec![crate::model::Node {
                uuid: 1,
                name: "root".to_owned(),
                enabled: true,
                zsort: 10.0,
                offset: TransformOffset::default(),
                lock_to_root: false,
                parent: None,
                children: Vec::new(),
                kind: NodeKind::Group,
            }],
            params: vec![param],
            textures: Vec::new(),
            extensions: Vec::new(),
            swap_groups: Vec::new(),
            constraints: Vec::new(),
            softbody: None,
            skin: None,
            part_sets: Vec::new(),
            sprites: Vec::new(),
            dropped_texture_slots: 0,
            dropped_unsupported_bindings: 0,
            skipped_bindings: 0,
            tga_rle_line_crossings: 0,
        };
        let mut ev = Evaluator::new(model);
        assert!((ev.abs_zsort(0) - 13.0).abs() < 1e-6);
        ev.begin_frame();
        ev.set_param_index(0, Vec2::new(1.0, 0.0));
        ev.end_frame(0.0);
        assert!((ev.abs_zsort(0) - 17.0).abs() < 1e-6);
    }

    #[test]
    fn rk4_reverts_wholly_on_non_finite() {
        let out = rk4([1.0f32, 2.0], 0.5, |_| [f32::INFINITY, 0.0]);
        assert_eq!(out, [1.0, 2.0]);
    }
}
