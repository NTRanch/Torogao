//! Native NLA evaluation: the evaluated pose a Blender
//! scene's animation stacks produce, computed outside
//! Blender.
//!
//! Every law here was fitted against Blender 5.3.0 oracle
//! stacks on the bench's synthetic rig (the `work/nla`
//! stack battery; see the build-out account), never from
//! documentation or memory:
//!
//! - Tracks accumulate in list order; a later track blends
//!   over the accumulated result of the earlier ones. A
//!   muted track or strip contributes nothing; if any track
//!   in a stack is solo, only the solo tracks contribute.
//! - The first strip to touch a channel sets its value
//!   outright; blend modes and blend ramps apply only to
//!   later strips. The strip `influence` property is NOT a
//!   factor: in every probed configuration (0.25, 0.5, on
//!   REPLACE and ADD strips, single and stacked) the
//!   evaluator ignored it; only `blend_in` / `blend_out`
//!   modulate a strip's factor.
//! - Strip time: `t = (frame - frame_start) / scale`
//!   action frames, tiling over the action's frame range
//!   (`t mod action_length`); at the strip's own end frame
//!   the last tile's end value holds. Reversed strips play
//!   the same tiling backwards. (`repeat` had no observable
//!   effect in the probes: tiling is driven by the strip's
//!   frame range, not by the repeat count.)
//! - Extrapolation: NOTHING contributes only inside the
//!   strip's range; HOLD contributes the edge value at every
//!   frame outside it; HOLD_FORWARD holds only after the
//!   end. Extrapolated contributions carry full factor.
//! - Blend laws are componentwise, quaternions included,
//!   except COMBINE on a rotation, which is quaternion
//!   multiplication:
//!   REPLACE lerp(acc, val, f); ADD acc + val * f;
//!   SUBTRACT acc - val * f;
//!   MULTIPLY acc * (1 + (val - 1) * f);
//!   COMBINE rotation: acc * slerp(identity, val, f);
//!   scale: the MULTIPLY law; anything else: the ADD law.
//! - An active action on an AnimData evaluates as a topmost
//!   REPLACE strip over that AnimData's stack, per channel
//!   (probed: an active action not touching a channel leaves
//!   the stack's value for it in place).
//!
//! Named limits: strips with animated influence or animated
//! time are refused (the bench's flatten never read them);
//! transition strips are refused; a rotation channel whose
//! curves cover only some components is refused (Blender
//! would fill from the live property, which the neutral
//! document does not carry); `use_auto_blend` ramp lengths
//! come from same-track overlaps (unprobed — no bench or
//! gate strip uses it).

use std::collections::BTreeMap;

use serde_json::Value;

use crate::convert::{assemble_flatten, euler_to_quat};
use crate::doc;
use crate::fcurve;
use crate::glb::RigBinding;
use crate::neutral::{ActionDoc, SceneDoc, StripDoc, TrackDoc};
use crate::{Refusal, Result};

/// One frame of evaluated pose: rotation quaternions and
/// locations per bone, values per morph (basis excluded).
pub struct PoseFrame {
    pub rotations: Vec<(String, [f64; 4])>,
    pub locations: Vec<(String, [f64; 3])>,
    pub morphs: Vec<(String, f64)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Class {
    Location,
    Scale,
    Morph,
}

/// A strip's evaluated channel values at one action frame.
#[derive(Default)]
struct StripPose {
    rotations: BTreeMap<String, [f64; 4]>,
    locations: BTreeMap<String, [Option<f64>; 3]>,
    scales: BTreeMap<String, [Option<f64>; 3]>,
    morphs: BTreeMap<String, f64>,
}

fn parse_bone_path(path: &str) -> Option<(&str, &str)> {
    let rest = path.strip_prefix("pose.bones[\"")?;
    let end = rest.find("\"]")?;
    Some((&rest[..end], &rest[end + 3..]))
}

fn parse_key_path(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("key_blocks[\"")?;
    let end = rest.find("\"]")?;
    if &rest[end + 2..] == ".value" {
        Some(&rest[..end])
    } else {
        None
    }
}

fn evaluate_action(
    scene: &SceneDoc,
    action: &ActionDoc,
    frame: f64,
    strip_name: &str,
) -> Result<StripPose> {
    let mut pose = StripPose::default();
    let mut quat_parts: BTreeMap<String, [Option<f64>; 4]> = BTreeMap::new();
    let mut euler_parts: BTreeMap<String, [Option<f64>; 3]> = BTreeMap::new();
    for curve in &action.fcurves {
        if curve.data_path.ends_with("rotation_quaternion")
            || curve.data_path.ends_with("rotation_euler")
            || curve.data_path.ends_with("location")
            || curve.data_path.ends_with("scale")
        {
            if let Some((bone, prop)) = parse_bone_path(&curve.data_path) {
                let value = fcurve::evaluate(curve, frame)?;
                let idx = curve.array_index;
                match prop {
                    "rotation_quaternion" => {
                        if !(0..4).contains(&idx) {
                            return Err(Refusal(format!(
                                "strip '{strip_name}': bad quaternion index {idx}"
                            )));
                        }
                        quat_parts.entry(bone.to_string()).or_default()[idx as usize] = Some(value);
                    }
                    "rotation_euler" => {
                        if !(0..3).contains(&idx) {
                            return Err(Refusal(format!(
                                "strip '{strip_name}': bad euler index {idx}"
                            )));
                        }
                        euler_parts.entry(bone.to_string()).or_default()[idx as usize] =
                            Some(value);
                    }
                    "location" if (0..3).contains(&idx) => {
                        pose.locations.entry(bone.to_string()).or_default()[idx as usize] =
                            Some(value);
                    }
                    "scale" if (0..3).contains(&idx) => {
                        pose.scales.entry(bone.to_string()).or_default()[idx as usize] =
                            Some(value);
                    }
                    _ => {}
                }
                continue;
            }
        }
        if let Some(morph) = parse_key_path(&curve.data_path) {
            pose.morphs
                .insert(morph.to_string(), fcurve::evaluate(curve, frame)?);
        }
    }
    let modes: BTreeMap<String, String> = scene
        .armature
        .as_ref()
        .map(|a| a.pose_rotation_modes.iter().cloned().collect())
        .unwrap_or_default();
    for (bone, parts) in quat_parts {
        // Blender's component order is (w, x, y, z); the
        // clip order is (x, y, z, w).
        match parts {
            [Some(w), Some(x), Some(y), Some(z)] => {
                pose.rotations.insert(bone, [x, y, z, w]);
            }
            _ => {
                return Err(Refusal(format!(
                    "strip '{strip_name}': rotation channel for \
                     '{bone}' covers only some components; the \
                     native evaluator requires complete channels"
                )));
            }
        }
    }
    for (bone, parts) in euler_parts {
        match parts {
            [Some(x), Some(y), Some(z)] => {
                let mode = modes.get(&bone).map(String::as_str).unwrap_or("XYZ");
                pose.rotations.insert(bone, euler_to_quat([x, y, z], mode));
            }
            _ => {
                return Err(Refusal(format!(
                    "strip '{strip_name}': euler channel for \
                     '{bone}' covers only some components"
                )));
            }
        }
    }
    Ok(pose)
}

/// The strip's action frame at a scene frame, or None when
/// the strip contributes nothing there.
fn strip_action_frame(strip: &StripDoc, frame: f64) -> Option<f64> {
    let fs = strip.frame_start;
    let fe = strip.frame_end;
    let afs = strip.action_frame_start;
    let afe = strip.action_frame_end;
    let len = afe - afs;
    if len <= 0.0 || strip.scale == 0.0 {
        return None;
    }
    let map = |f: f64| -> f64 {
        let t = (f - fs) / strip.scale;
        let mut r = t.rem_euclid(len);
        if r == 0.0 && t > 0.0 && f == fe {
            r = len;
        }
        if strip.use_reverse { afe - r } else { afs + r }
    };
    if (fs..=fe).contains(&frame) {
        return Some(map(frame));
    }
    match strip.extrapolation.as_str() {
        "NOTHING" => None,
        "HOLD_FORWARD" if frame < fs => None,
        _ => Some(map(if frame < fs { fs } else { fe })),
    }
}

/// The strip's blend factor at a scene frame: the
/// blend_in / blend_out ramps only (see the module's fitted
/// laws on the inert `influence` property).
fn blend_factor(strip: &StripDoc, track: &TrackDoc, frame: f64) -> f64 {
    if frame < strip.frame_start || frame > strip.frame_end {
        return 1.0;
    }
    let (mut in_len, mut out_len) = (strip.blend_in, strip.blend_out);
    if strip.use_auto_blend {
        in_len = 0.0;
        out_len = 0.0;
        let mut previous_end: Option<f64> = None;
        let mut next_start: Option<f64> = None;
        for other in &track.strips {
            if other.frame_end <= strip.frame_start && other.frame_end > strip.frame_start - 1e9 {
                previous_end =
                    Some(previous_end.map_or(other.frame_end, |e: f64| e.max(other.frame_end)));
            }
            if other.frame_start >= strip.frame_end {
                next_start =
                    Some(next_start.map_or(other.frame_start, |s: f64| s.min(other.frame_start)));
            }
        }
        if let Some(end) = previous_end {
            if end > strip.frame_start {
                in_len = end - strip.frame_start;
            }
        }
        if let Some(start) = next_start {
            if start < strip.frame_end {
                out_len = strip.frame_end - start;
            }
        }
    }
    let mut factor = 1.0_f64;
    if in_len > 0.0 && frame < strip.frame_start + in_len {
        factor *= (frame - strip.frame_start) / in_len;
    }
    if out_len > 0.0 && frame > strip.frame_end - out_len {
        factor *= (strip.frame_end - frame) / out_len;
    }
    factor.clamp(0.0, 1.0)
}

fn quat_mul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let (ax, ay, az, aw) = (a[0], a[1], a[2], a[3]);
    let (bx, by, bz, bw) = (b[0], b[1], b[2], b[3]);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

fn slerp_from_identity(q: [f64; 4], t: f64) -> [f64; 4] {
    let mut q = q;
    if q[3] < 0.0 {
        q = [-q[0], -q[1], -q[2], -q[3]];
    }
    let w = q[3].clamp(-1.0, 1.0);
    let angle = w.acos();
    let sin = angle.sin();
    if sin.abs() < 1e-12 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let s = (angle * t).sin() / sin;
    [q[0] * s, q[1] * s, q[2] * s, (angle * t).cos()]
}

fn blend_scalar(acc: f64, val: f64, mode: &str, factor: f64, class: Class) -> f64 {
    match mode {
        "REPLACE" => acc + (val - acc) * factor,
        "ADD" => acc + val * factor,
        "SUBTRACT" => acc - val * factor,
        "MULTIPLY" => acc * (1.0 + (val - 1.0) * factor),
        "COMBINE" => match class {
            Class::Scale => acc * (1.0 + (val - 1.0) * factor),
            _ => acc + val * factor,
        },
        _ => acc,
    }
}

fn blend_quat(acc: [f64; 4], val: [f64; 4], mode: &str, factor: f64) -> [f64; 4] {
    match mode {
        "REPLACE" => {
            let mut out = [0.0; 4];
            for i in 0..4 {
                out[i] = acc[i] + (val[i] - acc[i]) * factor;
            }
            out
        }
        "ADD" => {
            let mut out = [0.0; 4];
            for i in 0..4 {
                out[i] = acc[i] + val[i] * factor;
            }
            out
        }
        "SUBTRACT" => {
            let mut out = [0.0; 4];
            for i in 0..4 {
                out[i] = acc[i] - val[i] * factor;
            }
            out
        }
        "MULTIPLY" => {
            let mut out = [0.0; 4];
            for i in 0..4 {
                out[i] = acc[i] * (1.0 + (val[i] - 1.0) * factor);
            }
            out
        }
        "COMBINE" => quat_mul(acc, slerp_from_identity(val, factor)),
        _ => acc,
    }
}

struct Accumulator {
    rotations: BTreeMap<String, [f64; 4]>,
    locations: BTreeMap<String, ([f64; 3], [bool; 3])>,
    /// Scale channels are evaluated and blended by the
    /// same laws; the flatten's channel surface has no
    /// scale consumer (the Python flatten read basis
    /// quats, root translation and morphs only), so they
    /// are accumulated but not emitted.
    scales: BTreeMap<String, ([f64; 3], [bool; 3])>,
    morphs: BTreeMap<String, f64>,
}

impl Accumulator {
    fn apply(&mut self, pose: &StripPose, mode: &str, factor: f64) {
        for (bone, value) in &pose.rotations {
            match self.rotations.get(bone) {
                None => {
                    self.rotations.insert(bone.clone(), *value);
                }
                Some(acc) => {
                    let blended = blend_quat(*acc, *value, mode, factor);
                    self.rotations.insert(bone.clone(), blended);
                }
            }
        }
        for (bone, parts) in &pose.locations {
            let entry = self
                .locations
                .entry(bone.clone())
                .or_insert(([0.0; 3], [false; 3]));
            for i in 0..3 {
                if let Some(value) = parts[i] {
                    if entry.1[i] {
                        entry.0[i] = blend_scalar(entry.0[i], value, mode, factor, Class::Location);
                    } else {
                        entry.0[i] = value;
                        entry.1[i] = true;
                    }
                }
            }
        }
        for (bone, parts) in &pose.scales {
            let entry = self
                .scales
                .entry(bone.clone())
                .or_insert(([1.0; 3], [false; 3]));
            for i in 0..3 {
                if let Some(value) = parts[i] {
                    if entry.1[i] {
                        entry.0[i] = blend_scalar(entry.0[i], value, mode, factor, Class::Scale);
                    } else {
                        entry.0[i] = value;
                        entry.1[i] = true;
                    }
                }
            }
        }
        for (name, value) in &pose.morphs {
            match self.morphs.get(name) {
                None => {
                    self.morphs.insert(name.clone(), *value);
                }
                Some(acc) => {
                    let blended = blend_scalar(*acc, *value, mode, factor, Class::Morph);
                    self.morphs.insert(name.clone(), blended);
                }
            }
        }
    }

    /// The active action's outright REPLACE over the stack.
    fn apply_top(&mut self, pose: &StripPose) {
        for (bone, value) in &pose.rotations {
            self.rotations.insert(bone.clone(), *value);
        }
        for (bone, parts) in &pose.locations {
            let entry = self
                .locations
                .entry(bone.clone())
                .or_insert(([0.0; 3], [false; 3]));
            for i in 0..3 {
                if let Some(value) = parts[i] {
                    entry.0[i] = value;
                    entry.1[i] = true;
                }
            }
        }
        for (bone, parts) in &pose.scales {
            let entry = self
                .scales
                .entry(bone.clone())
                .or_insert(([1.0; 3], [false; 3]));
            for i in 0..3 {
                if let Some(value) = parts[i] {
                    entry.0[i] = value;
                    entry.1[i] = true;
                }
            }
        }
        for (name, value) in &pose.morphs {
            self.morphs.insert(name.clone(), *value);
        }
    }
}

fn evaluate_stack(
    scene: &SceneDoc,
    tracks: &[TrackDoc],
    frame: f64,
    acc: &mut Accumulator,
    morph_stack: bool,
) -> Result<()> {
    let any_solo = tracks.iter().any(|t| t.solo);
    for track in tracks {
        if track.mute || (any_solo && !track.solo) {
            continue;
        }
        for strip in &track.strips {
            if strip.mute {
                continue;
            }
            if strip.strip_type != "CLIP" {
                return Err(Refusal(format!(
                    "strip '{}' has type {}; only CLIP (action) \
                     strips are evaluated natively",
                    strip.name, strip.strip_type
                )));
            }
            if strip.use_animated_influence || strip.use_animated_time {
                return Err(Refusal(format!(
                    "strip '{}' animates its influence or time; \
                     the native evaluator refuses it by name",
                    strip.name
                )));
            }
            let Some(action_name) = &strip.action else {
                continue;
            };
            let Some(action) = scene.actions.iter().find(|a| &a.name == action_name) else {
                return Err(Refusal(format!(
                    "strip '{}' names missing action '{action_name}'",
                    strip.name
                )));
            };
            let Some(af) = strip_action_frame(strip, frame) else {
                continue;
            };
            let mut pose = evaluate_action(scene, action, af, &strip.name)?;
            if morph_stack {
                pose.rotations.clear();
                pose.locations.clear();
                pose.scales.clear();
            } else {
                pose.morphs.clear();
            }
            let factor = blend_factor(strip, track, frame);
            acc.apply(&pose, &strip.blend_type, factor);
        }
    }
    Ok(())
}

/// Evaluate the scene's full animation state at a frame:
/// both NLA stacks, then each AnimData's active action as
/// the topmost REPLACE.
pub fn evaluate_pose(scene: &SceneDoc, frame: f64) -> Result<PoseFrame> {
    let mut acc = Accumulator {
        rotations: BTreeMap::new(),
        locations: BTreeMap::new(),
        scales: BTreeMap::new(),
        morphs: BTreeMap::new(),
    };
    if let Some(animation) = &scene.animation {
        evaluate_stack(scene, &animation.tracks, frame, &mut acc, false)?;
        evaluate_stack(scene, &animation.key_tracks, frame, &mut acc, true)?;
        if let Some(name) = &animation.active_action {
            if let Some(action) = scene.actions.iter().find(|a| &a.name == name) {
                let mut pose = evaluate_action(scene, action, frame, name)?;
                pose.morphs.clear();
                acc.apply_top(&pose);
            }
        }
    }
    if let Some(body) = &scene.body {
        if let Some(name) = &body.key_action {
            if let Some(action) = scene.actions.iter().find(|a| &a.name == name) {
                let mut pose = evaluate_action(scene, action, frame, name)?;
                pose.rotations.clear();
                pose.locations.clear();
                pose.scales.clear();
                acc.apply_top(&pose);
            }
        }
    }
    let mut rotations = Vec::new();
    let mut locations = Vec::new();
    if let Some(armature) = &scene.armature {
        for bone in &armature.bones {
            rotations.push((
                bone.name.clone(),
                acc.rotations
                    .get(&bone.name)
                    .copied()
                    .unwrap_or([0.0, 0.0, 0.0, 1.0]),
            ));
            locations.push((
                bone.name.clone(),
                acc.locations
                    .get(&bone.name)
                    .map(|(value, _)| *value)
                    .unwrap_or([0.0; 3]),
            ));
        }
    }
    let mut morphs = Vec::new();
    if let Some(body) = &scene.body {
        for name in body.shape_keys.iter().skip(1) {
            morphs.push((name.clone(), acc.morphs.get(name).copied().unwrap_or(0.0)));
        }
    }
    Ok(PoseFrame {
        rotations,
        locations,
        morphs,
    })
}

/// The evaluated flatten with the pose coming from the
/// native NLA evaluator instead of Blender samples: the
/// same document `flatten_from_samples` produces. The
/// argument list mirrors that function's call shape.
#[allow(clippy::too_many_arguments)]
pub fn flatten_from_nla(
    scene: &SceneDoc,
    binding: &RigBinding,
    name: &str,
    rig: &str,
    session: &str,
    start: i64,
    end: i64,
    loop_range: Option<(i64, i64)>,
    actor: &str,
) -> Result<Value> {
    let rate = (scene.scene.fps, scene.scene.fps_base.round() as i64);
    let mut document = doc::new_document(name, rig, rate, start, end, loop_range);
    doc::append_op(
        &mut document,
        actor,
        session,
        &format!("evaluated flatten of the nla stack, frames {start}..{end}"),
    );
    for line in crate::convert::strip_layout_lines(scene) {
        doc::append_op(&mut document, actor, session, &line);
    }
    let mut frames = Vec::new();
    for frame in start..=end {
        let pose = evaluate_pose(scene, frame as f64)?;
        let root_loc = pose
            .locations
            .iter()
            .find(|(name, _)| name == &binding.root_joint)
            .map(|(_, value)| *value);
        frames.push((frame, pose.rotations, root_loc, pose.morphs));
    }
    assemble_flatten(&mut document, scene, binding, frames.into_iter())?;
    Ok(document)
}
