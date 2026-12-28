//! Mode B — rig trial: a GLB plus a `torogao-motion-clip/2`
//! clip (and an optional `torogao-facecurves/1` document),
//! rendered as stills through torogao-render3d's Vulkan
//! backend. Playback is successive on-demand renders at the
//! clip's own authored rate; the viewer imposes no rate.
//!
//! Pose binding (the binder of record, `bind_idle.py`):
//! joint rotation values are pose deltas composing onto the
//! node's rest rotation; the Hips translation channel is
//! absolute glTF-local; parameters are per-mille states
//! bound onto their grammar carriers (delta-from-frame-0 for
//! the face params, absolute for the carriers — see
//! [`crate::census`]). Joint matrices are
//! `world * inverse_bind`, composed parents-first.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use torogao_render3d::backend::vulkan::VulkanBackend;
use torogao_render3d::backend::{DrawFrame, RenderBackend, pack_scene};
use torogao_render3d::math::{Mat4, Quat};
use torogao_render3d::model::{Model, load_model};
use torogao_render3d::setscene::plate_rig_scene;

use crate::census::{MorphCensus, RigCensus, RigCensusInputs, build_rig_census};
use crate::clip2::{Clip2, TargetKind};
use crate::face::{FaceCurves, face_frame_for};
use crate::{SliderSpec, TrialError};

/// Rig render width in pixels.
pub const RIG_WIDTH: u32 = 640;
/// Rig render height in pixels.
pub const RIG_HEIGHT: u32 = 768;

/// Per-mille full scale for clip parameter values.
const PER_MILLE: f64 = 1000.0;

/// How far a degenerate (min == max) parameter slider range
/// expands, in per-mille units, centred on the value and
/// clamped to the per-mille domain `[0, 1000]`. Decided here
/// and recorded: the brief's `[0, 1]` suggestion is the
/// morph-weight domain; clip parameters live in per-mille,
/// so the sane centred range is the per-mille one.
const DEGENERATE_EXPAND_PM: f64 = 500.0;

/// A loaded GLB (+ optional clip / facecurves) under trial.
pub struct RigSession {
    model: Model,
    label: String,
    clip: Option<Clip2>,
    clip_label: Option<String>,
    face: Option<FaceCurves>,
    face_label: Option<String>,
    expected_pin: Option<String>,
    census: RigCensus,
    /// Current frame (clip frames; 0 without a clip).
    pub frame: i64,
    param_overrides: BTreeMap<String, f64>,
    morph_overrides: BTreeMap<String, f32>,
    joint_overrides: BTreeMap<String, Vec<f64>>,
    face_overrides: BTreeMap<String, f32>,
    backend: Option<VulkanBackend>,
    packed: Option<torogao_render3d::backend::PackedScene>,
    backend_note: String,
}

fn morph_census(model: &Model) -> Vec<MorphCensus> {
    let mut out = Vec::new();
    for (mesh_idx, mesh) in model.meshes.iter().enumerate() {
        for (target_idx, name) in mesh.target_names.iter().enumerate() {
            out.push(MorphCensus {
                mesh: mesh_idx,
                mesh_name: mesh.name.clone(),
                name: name.clone(),
                default_weight: mesh.default_weights.get(target_idx).copied().unwrap_or(0.0),
            });
        }
    }
    out
}

impl RigSession {
    /// Load a GLB from bytes.
    ///
    /// # Errors
    /// The render3d loader's typed errors, verbatim.
    pub fn load(label: &str, bytes: &[u8]) -> Result<RigSession, TrialError> {
        let model = load_model(bytes).map_err(|e| TrialError::Render(e.to_string()))?;
        let node_names: Vec<String> = model.nodes.iter().map(|n| n.name.clone()).collect();
        let census = build_rig_census(RigCensusInputs {
            model_label: label,
            glb_nodes: model.nodes.len(),
            glb_joints: model.skin.joints.len(),
            node_names: &node_names,
            morphs: &morph_census(&model),
            clip_label: None,
            clip: None,
            expected_pin: None,
            face_label: None,
            face: None,
        });
        Ok(RigSession {
            model,
            label: label.to_string(),
            clip: None,
            clip_label: None,
            face: None,
            face_label: None,
            expected_pin: None,
            census,
            frame: 0,
            param_overrides: BTreeMap::new(),
            morph_overrides: BTreeMap::new(),
            joint_overrides: BTreeMap::new(),
            face_overrides: BTreeMap::new(),
            backend: None,
            packed: None,
            backend_note: String::new(),
        })
    }

    /// Attach a clip and (optionally) the expected rig pin;
    /// rebuilds the census. Playback permission is a census
    /// fact (`playback_allowed`), not decided here.
    pub fn set_clip(&mut self, label: &str, clip: Clip2, expected_pin: Option<&str>) {
        self.clip_label = Some(label.to_string());
        self.expected_pin = expected_pin.map(str::to_string);
        self.clip = Some(clip);
        self.frame = self.clip.as_ref().map_or(0, |c| c.range.start);
        self.rebuild_census();
    }

    /// Attach a facecurves document; rebuilds the census.
    pub fn set_face(&mut self, label: &str, face: FaceCurves) {
        self.face_label = Some(label.to_string());
        self.face = Some(face);
        self.rebuild_census();
    }

    fn rebuild_census(&mut self) {
        let node_names: Vec<String> = self.model.nodes.iter().map(|n| n.name.clone()).collect();
        self.census = build_rig_census(RigCensusInputs {
            model_label: &self.label,
            glb_nodes: self.model.nodes.len(),
            glb_joints: self.model.skin.joints.len(),
            node_names: &node_names,
            morphs: &morph_census(&self.model),
            clip_label: self.clip_label.as_deref(),
            clip: self.clip.as_ref(),
            expected_pin: self.expected_pin.as_deref(),
            face_label: self.face_label.as_deref(),
            face: self.face.as_ref(),
        });
    }

    /// The census of record for this load.
    #[must_use]
    pub fn census(&self) -> &RigCensus {
        &self.census
    }

    /// The loaded clip, when any.
    #[must_use]
    pub fn clip(&self) -> Option<&Clip2> {
        self.clip.as_ref()
    }

    /// Set the current frame, clamped to the clip range.
    pub fn set_frame(&mut self, frame: i64) {
        if let Some(clip) = &self.clip {
            self.frame = frame.clamp(clip.range.start, clip.range.end);
        } else {
            self.frame = 0;
        }
    }

    /// Advance one frame at playback, wrapping inside the
    /// clip's loop range.
    pub fn advance(&mut self) {
        if let Some(clip) = &self.clip {
            let mut next = self.frame + 1;
            if next > clip.loop_range.end {
                next = clip.loop_range.start;
            }
            self.frame = next;
        }
    }

    // -- evaluated state -------------------------------------

    /// Per-mille value of one parameter channel right now:
    /// the slider override wins, else the clip sample at the
    /// current frame, else a facecurves drive (per-mille).
    fn param_value_pm(&self, name: &str) -> Option<f64> {
        if let Some(v) = self.param_overrides.get(name) {
            return Some(*v);
        }
        if let (Some(face), Some(clip)) = (&self.face, &self.clip) {
            if let Some(ch) = face.channels.iter().find(|c| c.name == name) {
                let idx = face_frame_for(self.frame, clip.rate, face.fps);
                return Some(f64::from(ch.value_at(idx)) * PER_MILLE);
            }
        }
        let clip = self.clip.as_ref()?;
        if !self.census.playback_allowed {
            return None;
        }
        let ch = clip
            .channels
            .iter()
            .find(|c| c.target.kind == TargetKind::Parameter && c.target.name == name)?;
        Some(ch.sample(frame_f64(self.frame))[0])
    }

    /// Morph weights by target name for the current state.
    fn morph_weights_by_name(&self) -> BTreeMap<String, f32> {
        let mut weights: BTreeMap<String, f32> = BTreeMap::new();
        if let Some(clip) = &self.clip {
            if self.census.playback_allowed {
                for ch in &clip.channels {
                    if ch.target.kind != TargetKind::Parameter {
                        continue;
                    }
                    let Some(value) = self.param_value_pm(&ch.target.name) else {
                        continue;
                    };
                    let base = ch.sample(frame_f64(clip.range.start))[0];
                    apply_param_binding(&mut weights, &ch.target.name, value, base, &self.model);
                }
            }
        }
        // Facecurves channels that name morph targets directly.
        if let (Some(face), Some(clip)) = (&self.face, &self.clip) {
            let idx = face_frame_for(self.frame, clip.rate, face.fps);
            for ch in &face.channels {
                let driven = self
                    .face_overrides
                    .get(&ch.name)
                    .copied()
                    .unwrap_or_else(|| ch.value_at(idx));
                if self
                    .model
                    .meshes
                    .iter()
                    .any(|m| m.target_names.contains(&ch.name))
                {
                    weights.insert(ch.name.clone(), driven.clamp(0.0, 1.0));
                }
            }
        }
        for (name, v) in &self.morph_overrides {
            weights.insert(name.clone(), *v);
        }
        weights
    }

    /// Joint matrices (`world * inverse_bind`, skin order)
    /// for the current state.
    fn joint_matrices(&self) -> Vec<[f32; 16]> {
        let mut locals: Vec<Mat4> = self.model.nodes.iter().map(|n| n.local).collect();
        if let Some(clip) = &self.clip {
            if self.census.playback_allowed {
                // Collect per-node TRS overrides first so a
                // node with both channels composes once.
                let mut translations: BTreeMap<usize, [f64; 3]> = BTreeMap::new();
                let mut rotations: BTreeMap<usize, [f64; 4]> = BTreeMap::new();
                for ch in &clip.channels {
                    if ch.target.kind != TargetKind::Joint {
                        continue;
                    }
                    let Some(node) = self.model.node_named(&ch.target.name) else {
                        continue; // unresolved: census-listed, excluded
                    };
                    let key = format!("{}|{}", ch.target.name, ch.target.property);
                    let value = match self.joint_overrides.get(&key) {
                        Some(v) => v.clone(),
                        None => ch.sample(frame_f64(self.frame)),
                    };
                    match ch.target.property.as_str() {
                        "rotation" if value.len() == 4 => {
                            rotations.insert(node, [value[0], value[1], value[2], value[3]]);
                        }
                        "translation" if value.len() == 3 => {
                            translations.insert(node, [value[0], value[1], value[2]]);
                        }
                        _ => {}
                    }
                }
                for (node, delta) in &rotations {
                    let rest = &self.model.nodes[*node];
                    let composed = Quat::from_array(rest.rotation)
                        .multiply(Quat::from_array(*delta))
                        .normalized();
                    let translation = translations.get(node).copied().unwrap_or(rest.translation);
                    locals[*node] = Mat4::from_trs(
                        translation,
                        [composed.x, composed.y, composed.z, composed.w],
                        rest.scale,
                    );
                }
                for (node, translation) in &translations {
                    if rotations.contains_key(node) {
                        continue;
                    }
                    let rest = &self.model.nodes[*node];
                    locals[*node] = Mat4::from_trs(*translation, rest.rotation, rest.scale);
                }
            }
        }
        // Parents-first walk (GLB node order is not a walk).
        let mut order: Vec<usize> = Vec::with_capacity(self.model.nodes.len());
        let mut state = vec![0_u8; self.model.nodes.len()];
        fn visit(
            node: usize,
            nodes: &[torogao_render3d::model::Node],
            state: &mut [u8],
            out: &mut Vec<usize>,
        ) {
            if state[node] != 0 {
                return;
            }
            state[node] = 1;
            if let Some(parent) = nodes[node].parent {
                visit(parent, nodes, state, out);
            }
            out.push(node);
        }
        for node in 0..self.model.nodes.len() {
            visit(node, &self.model.nodes, &mut state, &mut order);
        }
        let mut worlds = vec![Mat4::IDENTITY; self.model.nodes.len()];
        for &node in &order {
            worlds[node] = match self.model.nodes[node].parent {
                Some(parent) => worlds[parent].multiply(locals[node]),
                None => locals[node],
            };
        }
        self.model
            .skin
            .joints
            .iter()
            .enumerate()
            .map(|(joint, &node)| {
                worlds[node]
                    .multiply(self.model.skin.inverse_bind[joint])
                    .to_f32_cols()
            })
            .collect()
    }

    fn draw_frame(&self) -> DrawFrame {
        let by_name = self.morph_weights_by_name();
        let mesh_weights =
            self.model
                .meshes
                .iter()
                .map(|mesh| {
                    mesh.target_names
                        .iter()
                        .enumerate()
                        .map(|(i, name)| {
                            by_name.get(name).copied().unwrap_or_else(|| {
                                mesh.default_weights.get(i).copied().unwrap_or(0.0)
                            })
                        })
                        .collect::<Vec<f32>>()
                })
                .collect();
        DrawFrame {
            frame: u32::try_from(self.frame.max(0)).unwrap_or(0),
            joint_matrices: self.joint_matrices(),
            mesh_weights,
            visible_meshes: vec![true; self.model.meshes.len()],
            include_set: false,
            toy_model: Mat4::IDENTITY,
            jiggle_offsets: None,
        }
    }

    /// Render the current state through the Vulkan backend:
    /// `(rgba, width, height)`. The backend and packed scene
    /// are created once and reused (the frame cache the brief
    /// allows is the caller's scratch, not this session).
    ///
    /// # Errors
    /// [`TrialError::Render`] on backend creation, upload, or
    /// render failure (an environmental shortfall is reported
    /// as such by the caller, never waived).
    pub fn render(&mut self) -> Result<(Vec<u8>, u32, u32), TrialError> {
        if self.backend.is_none() {
            let mut backend =
                VulkanBackend::new().map_err(|e| TrialError::Render(e.to_string()))?;
            self.backend_note = backend.describe();
            let view = view_matrix([0.0, 1.0, 3.1], [0.0, 0.85, 0.0], [0.0, 1.0, 0.0]);
            let scene = plate_rig_scene(view.inverse());
            let packed = pack_scene(&self.model, &scene);
            backend
                .upload_scene(&packed, RIG_WIDTH, RIG_HEIGHT)
                .map_err(|e| TrialError::Render(e.to_string()))?;
            self.packed = Some(packed);
            self.backend = Some(backend);
        }
        let draw = self.draw_frame();
        let backend = self.backend.as_mut().expect("backend just created");
        let frame = backend
            .render_frame(&draw)
            .map_err(|e| TrialError::Render(e.to_string()))?;
        Ok((frame.rgba, frame.width, frame.height))
    }

    /// The backend identification line, once a render ran.
    #[must_use]
    pub fn backend_note(&self) -> &str {
        &self.backend_note
    }

    // -- sliders ----------------------------------------------

    /// Slider specs generated from the census: parameter
    /// channels, joint-channel components, uncovered morphs,
    /// facecurves channels. Nothing is hardcoded — every row
    /// traces to a census entry.
    #[must_use]
    pub fn sliders(&self) -> Vec<SliderSpec> {
        let mut out = Vec::new();
        if let Some(clip) = &self.clip {
            for ch in &clip.channels {
                match ch.target.kind {
                    TargetKind::Parameter => {
                        let range = ch.key_range();
                        let (mut lo, mut hi) = (range[0].0, range[0].1);
                        if (hi - lo).abs() < f64::EPSILON {
                            lo = (lo - DEGENERATE_EXPAND_PM).clamp(0.0, PER_MILLE);
                            hi = (hi + DEGENERATE_EXPAND_PM).clamp(0.0, PER_MILLE);
                        }
                        let value = self.param_value_pm(&ch.target.name).unwrap_or(range[0].0);
                        out.push(SliderSpec {
                            id: format!("param:{}", ch.target.name),
                            label: ch.target.name.clone(),
                            group: "clip parameters (per-mille)".to_string(),
                            min: lo,
                            max: hi,
                            value,
                            overridden: self.param_overrides.contains_key(&ch.target.name),
                        });
                    }
                    TargetKind::Joint => {
                        let range = ch.key_range();
                        let sampled = ch.sample(frame_f64(self.frame));
                        let key = format!("{}|{}", ch.target.name, ch.target.property);
                        let current = self.joint_overrides.get(&key).cloned().unwrap_or(sampled);
                        for (comp, (lo, hi)) in range.iter().enumerate() {
                            let (mut lo, mut hi) = (*lo, *hi);
                            if ch.target.property == "rotation" {
                                lo = -1.0;
                                hi = 1.0;
                            } else if (hi - lo).abs() < f64::EPSILON {
                                lo -= 0.1;
                                hi += 0.1;
                            }
                            out.push(SliderSpec {
                                id: format!("joint:{key}|{comp}"),
                                label: format!(
                                    "{} {} [{}]",
                                    ch.target.name, ch.target.property, comp
                                ),
                                group: "joint channel overrides".to_string(),
                                min: lo,
                                max: hi,
                                value: current.get(comp).copied().unwrap_or(0.0),
                                overridden: self.joint_overrides.contains_key(&key),
                            });
                        }
                    }
                }
            }
        }
        for morph in &self.census.morph_sliders {
            let value = self
                .morph_overrides
                .get(&morph.name)
                .copied()
                .unwrap_or(morph.default_weight);
            out.push(SliderSpec {
                id: format!("morph:{}", morph.name),
                label: format!("{} ({})", morph.name, morph.mesh_name),
                group: "GLB morph targets".to_string(),
                min: 0.0,
                max: 1.0,
                value: f64::from(value),
                overridden: self.morph_overrides.contains_key(&morph.name),
            });
        }
        if let Some(face) = &self.face {
            let clip_rate = self.clip.as_ref().map(|c| c.rate);
            for ch in &face.channels {
                let (lo, hi) = ch.value_range();
                let current = match (clip_rate, self.face_overrides.get(&ch.name)) {
                    (_, Some(v)) => *v,
                    (Some(rate), None) => ch.value_at(face_frame_for(self.frame, rate, face.fps)),
                    (None, None) => ch.value_at(0),
                };
                out.push(SliderSpec {
                    id: format!("face:{}", ch.name),
                    label: ch.name.clone(),
                    group: "facecurves channels".to_string(),
                    min: f64::from(lo),
                    max: f64::from(hi),
                    value: f64::from(current),
                    overridden: self.face_overrides.contains_key(&ch.name),
                });
            }
        }
        out
    }

    /// Set one slider by id; the value clamps to the slider's
    /// own range. Returns the clamped value.
    ///
    /// # Errors
    /// [`TrialError::Document`] on an unknown slider id.
    pub fn set_slider(&mut self, id: &str, value: f64) -> Result<f64, TrialError> {
        let spec = self
            .sliders()
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| TrialError::Document(format!("unknown rig slider {id:?}")))?;
        let clamped = value.clamp(spec.min, spec.max);
        if let Some(name) = id.strip_prefix("param:") {
            self.param_overrides.insert(name.to_string(), clamped);
        } else if let Some(name) = id.strip_prefix("morph:") {
            self.morph_overrides
                .insert(name.to_string(), clamped as f32);
        } else if let Some(name) = id.strip_prefix("face:") {
            self.face_overrides.insert(name.to_string(), clamped as f32);
        } else if let Some(rest) = id.strip_prefix("joint:") {
            // rest = "<name>|<property>|<component>"
            let (key, comp) = rest
                .rsplit_once('|')
                .ok_or_else(|| TrialError::Document(format!("bad joint slider {id:?}")))?;
            let comp: usize = comp
                .parse()
                .map_err(|_| TrialError::Document(format!("bad joint component {id:?}")))?;
            let (name, property) = key
                .split_once('|')
                .ok_or_else(|| TrialError::Document(format!("bad joint slider {id:?}")))?;
            let clip = self
                .clip
                .as_ref()
                .ok_or_else(|| TrialError::Document("joint slider without a clip".into()))?;
            let ch = clip
                .channels
                .iter()
                .find(|c| {
                    c.target.kind == TargetKind::Joint
                        && c.target.name == name
                        && c.target.property == property
                })
                .ok_or_else(|| TrialError::Document(format!("unknown joint channel {key:?}")))?;
            let mut current = self
                .joint_overrides
                .get(key)
                .cloned()
                .unwrap_or_else(|| ch.sample(frame_f64(self.frame)));
            if comp >= current.len() {
                return Err(TrialError::Document(format!(
                    "joint component {comp} out of range in {id:?}"
                )));
            }
            current[comp] = clamped;
            self.joint_overrides.insert(key.to_string(), current);
        }
        Ok(clamped)
    }

    /// Release one slider override.
    pub fn release(&mut self, id: &str) {
        if let Some(name) = id.strip_prefix("param:") {
            self.param_overrides.remove(name);
        } else if let Some(name) = id.strip_prefix("morph:") {
            self.morph_overrides.remove(name);
        } else if let Some(name) = id.strip_prefix("face:") {
            self.face_overrides.remove(name);
        } else if let Some(rest) = id.strip_prefix("joint:") {
            if let Some((key, _)) = rest.rsplit_once('|') {
                self.joint_overrides.remove(key);
            }
        }
    }

    /// Release every override (the Reset button).
    pub fn reset_all(&mut self) {
        self.param_overrides.clear();
        self.morph_overrides.clear();
        self.joint_overrides.clear();
        self.face_overrides.clear();
    }
}

/// Apply one per-mille parameter value onto morph weights,
/// per the grammar binding of record. `base_pm` is the
/// channel's value at the clip's range start (the delta
/// origin for the face params).
fn apply_param_binding(
    weights: &mut BTreeMap<String, f32>,
    name: &str,
    value_pm: f64,
    base_pm: f64,
    model: &Model,
) {
    let v = value_pm / PER_MILLE;
    let b = base_pm / PER_MILLE;
    let clamp01 = |x: f64| x.clamp(0.0, 1.0) as f32;
    let set = |weights: &mut BTreeMap<String, f32>, carrier: &str, w: f32| {
        weights.insert(carrier.to_string(), w);
    };
    if model
        .meshes
        .iter()
        .any(|m| m.target_names.iter().any(|t| t == name))
    {
        set(weights, name, clamp01(v));
        return;
    }
    match name {
        "eyelid_aperture" => {
            let da = v - b;
            set(weights, "Fac_Eye_Close", clamp01(-da.min(0.0)));
            set(weights, "Fac_Eye_L_Open", clamp01(da.max(0.0)));
            set(weights, "Fac_Eye_R_Open", clamp01(da.max(0.0)));
        }
        "brow_raise" => {
            let dr = v - b;
            set(weights, "Fac_Ebr_Up", clamp01(dr.max(0.0)));
            set(weights, "Fac_Ebr_Relax", clamp01((-dr).max(0.0)));
        }
        "brow_angle" => set(weights, "Fac_Ebr_Sad", clamp01((v - b).max(0.0))),
        "mouth_open" => set(weights, "Fac_Mth_Open", clamp01((v - b).max(0.0))),
        "mouth_shape" => set(weights, "Fac_Mth_Smile", clamp01(0.5 * (v - b).max(0.0))),
        "pupil_dilate" => set(weights, "Fac_Pupil_Dilate", clamp01(v)),
        "eye_gloss" => set(weights, "Fac_Eye_Gloss", clamp01(v)),
        "tear_sheen" => set(weights, "Fac_Tear_Sheen", clamp01(v).powf(0.6)),
        "blush_intensity" => set(weights, "Fac_Blush", clamp01(v).powf(0.6)),
        "blush_spread" => set(weights, "Fac_Blush_Spread", clamp01(v).powf(0.6)),
        "hair_swing_l" => set(weights, "Hair_Swing_L", clamp01(v)),
        "hair_swing_r" => set(weights, "Hair_Swing_R", clamp01(v)),
        "hair_swing_b" => set(weights, "Hair_Swing_B", clamp01(v)),
        "hair_part" => set(weights, "Hair_Part", clamp01(v)),
        "hair_wave" => set(weights, "Hair_Wave", clamp01(v)),
        "bust_settle" => set(weights, "Bust_Settle", clamp01(v)),
        "bust_lift" => set(weights, "Bust_Lift", clamp01(v)),
        "bust_press" => set(weights, "Bust_Press", clamp01(v)),
        // Material carriers and state-only params bind no
        // morph; the census lists them, so this is visible.
        _ => {}
    }
}

/// World -> camera view matrix for an eye/target/up camera
/// (glTF space; the camera looks along its -Z). The framing
/// is fixed for every rig shot so frames stay comparable.
fn view_matrix(eye: [f64; 3], target: [f64; 3], up: [f64; 3]) -> Mat4 {
    fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
        [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
    }
    fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    }
    fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }
    fn normalized(a: [f64; 3]) -> [f64; 3] {
        let len = dot(a, a).sqrt();
        [a[0] / len, a[1] / len, a[2] / len]
    }
    let forward = normalized(sub(target, eye));
    let right = normalized(cross(forward, up));
    let true_up = cross(right, forward);
    Mat4::from_rows([
        [right[0], right[1], right[2], -dot(right, eye)],
        [true_up[0], true_up[1], true_up[2], -dot(true_up, eye)],
        [-forward[0], -forward[1], -forward[2], dot(forward, eye)],
        [0.0, 0.0, 0.0, 1.0],
    ])
}

/// The current frame as a float for channel sampling. The
/// frame is an internally clamped clip frame (bounded by the
/// clip's own range at parse), so the conversion is exact
/// for any frame a real clip can name.
fn frame_f64(frame: i64) -> f64 {
    frame as f64
}
