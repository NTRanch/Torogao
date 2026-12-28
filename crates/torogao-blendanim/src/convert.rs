//! The Blender round-trip converter, natively: Blender
//! Action <-> `torogao-motion-clip/2`, per DESIGN.md section
//! 5.1, plus pose-asset import/export riding the same
//! converter, plus the evaluated NLA flatten. A faithful port
//! of the bench's `converter.py`; where the Python read live
//! Blender state, this port reads the neutral document
//! (`torogao-blend-anim/1`) the bridge exports, and where it
//! wrote Blender state, this port emits the build document
//! the bridge applies verbatim.
//!
//! Binding law (from the estate binders that froze Lana's
//! clips):
//! - a joint rotation channel's value IS the pose bone's
//!   local rotation quaternion (a delta from rest), stored
//!   [x, y, z, w];
//! - the root joint's translation channel holds absolute
//!   glTF node translations; a pose bone location binds as a
//!   delta from the rest translation, converted glTF ->
//!   Blender as (x, -z, y) and rotated by the inverse of the
//!   bone's matrix_local 3x3. Translation channels are bound
//!   for the root joint only; keyed locations on any other
//!   joint are a named refusal.
//!
//! Curve law (DESIGN.md sections 3.2 and 3.4): Bezier
//! segments convert to cubic Hermite parametrically, and
//! write back with handles at the segment thirds.
//! Easing-family interpolations and uneven component key
//! sets are baked to per-frame linear keys and named in the
//! op log. A flat Bezier handle on a rotation channel yields
//! a zero quaternion tangent, which the format refuses; such
//! a segment is sampled to per-frame linear keys and named.
//! Linear rotation segments are sampled in both directions:
//! the clip's linear rotation is slerp, an F-Curve's linear
//! is componentwise.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::doc;
use crate::fcurve;
use crate::glb::RigBinding;
use crate::neutral::{
    ActionDoc, BUILD_FORMAT, BoneDoc, BuildAction, BuildCurve, BuildDoc, BuildPoint, FCurveDoc,
    SampleDoc, SceneDoc,
};
use crate::{Refusal, Result};

// ----------------------------------------------------------------
// Small math (vectors, 3x3 matrices, quaternions in [x,y,z,w])
// ----------------------------------------------------------------

fn mat3_mul_vec(m: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

fn mat3_inverse(m: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let (a, b, c) = (m[0][0], m[0][1], m[0][2]);
    let (d, e, f) = (m[1][0], m[1][1], m[1][2]);
    let (g, h, i) = (m[2][0], m[2][1], m[2][2]);
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    let inv = 1.0 / det;
    [
        [
            (e * i - f * h) * inv,
            (c * h - b * i) * inv,
            (b * f - c * e) * inv,
        ],
        [
            (f * g - d * i) * inv,
            (a * i - c * g) * inv,
            (c * d - a * f) * inv,
        ],
        [
            (d * h - e * g) * inv,
            (b * g - a * h) * inv,
            (a * e - b * d) * inv,
        ],
    ]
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

fn quat_axis(axis: usize, angle: f64) -> [f64; 4] {
    let mut q = [0.0, 0.0, 0.0, (angle / 2.0).cos()];
    q[axis] = (angle / 2.0).sin();
    q
}

/// Euler angles to a quaternion, in Blender's order
/// convention: the named order reads as the intrinsic
/// composition, so 'XYZ' composes qz * qy * qx (x applied
/// first). Fitted against Blender's Euler.to_quaternion by
/// the converter parity harness.
pub fn euler_to_quat(euler: [f64; 3], order: &str) -> [f64; 4] {
    let quats = [
        quat_axis(0, euler[0]),
        quat_axis(1, euler[1]),
        quat_axis(2, euler[2]),
    ];
    let axis_of = |c: u8| match c {
        b'X' => 0usize,
        b'Y' => 1usize,
        _ => 2usize,
    };
    let bytes = order.as_bytes();
    if bytes.len() != 3 {
        return quats[0];
    }
    let (a, b, c) = (
        quats[axis_of(bytes[0])],
        quats[axis_of(bytes[1])],
        quats[axis_of(bytes[2])],
    );
    quat_mul(c, quat_mul(b, a))
}

// ----------------------------------------------------------------
// Basis conversion (the bind law's glTF <-> Blender frame change)
// ----------------------------------------------------------------

fn gltf_delta_to_blender(delta: [f64; 3]) -> [f64; 3] {
    [delta[0], -delta[2], delta[1]]
}

fn blender_delta_to_gltf(vec: [f64; 3]) -> [f64; 3] {
    [vec[0], vec[2], -vec[1]]
}

/// Pose bone location -> clip translation value for the root
/// joint: rest glTF translation + the glTF-frame delta.
pub fn hips_location_to_clip(binding: &RigBinding, bone: &BoneDoc, location: [f64; 3]) -> [f64; 3] {
    let rest = binding
        .rest_translation
        .get(&bone.name)
        .cloned()
        .unwrap_or([0.0; 3]);
    let d_bl = mat3_mul_vec(&bone.mat3(), location);
    let delta = blender_delta_to_gltf(d_bl);
    [rest[0] + delta[0], rest[1] + delta[1], rest[2] + delta[2]]
}

/// Clip translation value -> pose bone location (the
/// binders' formula).
pub fn clip_to_hips_location(binding: &RigBinding, bone: &BoneDoc, value: [f64; 3]) -> [f64; 3] {
    let rest = binding
        .rest_translation
        .get(&bone.name)
        .cloned()
        .unwrap_or([0.0; 3]);
    let delta = [value[0] - rest[0], value[1] - rest[1], value[2] - rest[2]];
    let d_bl = gltf_delta_to_blender(delta);
    mat3_mul_vec(&mat3_inverse(&bone.mat3()), d_bl)
}

// ----------------------------------------------------------------
// Action reading
// ----------------------------------------------------------------

pub const EASING_MODES: [&str; 10] = [
    "SINE", "QUAD", "CUBIC", "QUART", "QUINT", "EXPO", "CIRC", "BACK", "BOUNCE", "ELASTIC",
];

fn key_type_out(blender: &str) -> Option<&'static str> {
    match blender {
        "KEYFRAME" => Some("keyframe"),
        "BREAKDOWN" => Some("breakdown"),
        "MOVING_HOLD" => Some("moving_hold"),
        "EXTREME" => Some("extreme"),
        _ => None,
    }
}

fn key_type_in(clip: &str) -> Option<&'static str> {
    match clip {
        "keyframe" => Some("KEYFRAME"),
        "breakdown" => Some("BREAKDOWN"),
        "moving_hold" => Some("MOVING_HOLD"),
        "extreme" => Some("EXTREME"),
        _ => None,
    }
}

fn int_frame(x: f64, what: &str) -> Result<i64> {
    let frame = x.round() as i64;
    if (x - frame as f64).abs() > 1e-4 {
        return Err(Refusal(format!(
            "{what} sits at non-integer frame {x} — clip keys are integer \
             frames; move the key"
        )));
    }
    Ok(frame)
}

/// Parse a data_path into (kind, name, property): pose-bone
/// paths and shape-key paths, mirroring the converter's
/// regexes (greedy name up to the last `"].`).
fn parse_data_path(path: &str) -> Option<(String, String, String)> {
    if let Some(rest) = path.strip_prefix("pose.bones[\"") {
        let idx = rest.rfind("\"].")?;
        let name = &rest[..idx];
        let prop = &rest[idx + 3..];
        if matches!(
            prop,
            "rotation_quaternion" | "rotation_euler" | "location" | "scale"
        ) {
            return Some(("joint".to_string(), name.to_string(), prop.to_string()));
        }
        return None;
    }
    if let Some(rest) = path.strip_prefix("key_blocks[\"") {
        let idx = rest.rfind("\"].")?;
        let name = &rest[..idx];
        if &rest[idx + 3..] == "value" {
            return Some(("morph".to_string(), name.to_string(), "value".to_string()));
        }
        return None;
    }
    None
}

type GroupKey = (String, String, String);
type Groups = BTreeMap<GroupKey, BTreeMap<i64, FCurveDoc>>;

fn group_curves(action: Option<&ActionDoc>, groups: &mut Groups) {
    let Some(action) = action else { return };
    for fcurve in &action.fcurves {
        if let Some(key) = parse_data_path(&fcurve.data_path) {
            groups
                .entry(key)
                .or_default()
                .insert(fcurve.array_index, fcurve.clone());
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Vec3,
    Quat,
    Scalar,
}

/// Assemble clip keys for one channel from its component
/// fcurves. Bakes segments whose interpolation is not
/// uniformly step/linear/Bezier across components, and
/// channels whose components key unevenly. A faithful port
/// of `_channel_keys_from_curves`.
fn channel_keys_from_curves(
    curves: &BTreeMap<i64, FCurveDoc>,
    shape: Shape,
    notes: &mut Vec<String>,
) -> Result<Vec<Value>> {
    let mut comp_frames: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    for (index, fcurve) in curves {
        let mut frames = Vec::new();
        for kp in &fcurve.points {
            frames.push(int_frame(
                kp.co[0],
                &format!("key of {}", fcurve.data_path),
            )?);
        }
        comp_frames.insert(*index, frames);
    }
    let mut union: Vec<i64> = comp_frames
        .values()
        .flat_map(|fs| fs.iter().cloned())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    union.sort_unstable();
    let even = comp_frames.values().all(|fs| *fs == union);

    let point_at = |index: i64, frame: i64| -> Option<&crate::neutral::KeyPointDoc> {
        curves.get(&index)?.points.iter().find(|kp| {
            (kp.co[0].round() as i64) == frame && (kp.co[0] - frame as f64).abs() <= 1e-4
        })
    };
    let value_at = |frame: i64| -> Result<Value> {
        let mut comps = Vec::new();
        for index in curves.keys() {
            if let Some(kp) = point_at(*index, frame) {
                comps.push(kp.co[1]);
            } else {
                comps.push(fcurve::evaluate(&curves[index], frame as f64)?);
            }
        }
        Ok(match shape {
            Shape::Quat => {
                let (w, x, y, z) = (comps[0], comps[1], comps[2], comps[3]);
                serde_json::json!([x, y, z, w])
            }
            Shape::Scalar => serde_json::json!(comps[0]),
            Shape::Vec3 => serde_json::json!(comps),
        })
    };

    let mut keys: BTreeMap<i64, Value> = BTreeMap::new();
    let mut pending_in: BTreeMap<i64, Value> = BTreeMap::new();
    let mut baked = false;
    for si in 0..union.len().saturating_sub(1) {
        let (f0, f1) = (union[si], union[si + 1]);
        let dt = (f1 - f0) as f64;
        let mut modes: std::collections::BTreeSet<String> = Default::default();
        let mut easing: Option<String> = None;
        if even {
            for index in curves.keys() {
                let kp = point_at(*index, f0).expect("even channel keys every frame");
                modes.insert(kp.interpolation.clone());
                if EASING_MODES.contains(&kp.interpolation.as_str()) {
                    easing = Some(kp.interpolation.clone());
                }
            }
        }
        if !even || modes.len() != 1 || easing.is_some() {
            baked = true;
            for frame in f0..f1 {
                keys.insert(
                    frame,
                    serde_json::json!({
                        "frame": frame, "value": value_at(frame)?,
                        "interp": "linear",
                    }),
                );
            }
            if let (Some(easing), Some(key)) = (&easing, keys.get_mut(&f0)) {
                key["easing"] = Value::String(format!("blender:{easing}"));
            }
            continue;
        }
        let mode = modes.iter().next().unwrap().clone();
        match mode.as_str() {
            "CONSTANT" => {
                keys.insert(
                    f0,
                    serde_json::json!({
                        "frame": f0, "value": value_at(f0)?, "interp": "step",
                    }),
                );
            }
            "LINEAR" if shape == Shape::Quat => {
                for frame in f0..f1 {
                    keys.insert(
                        frame,
                        serde_json::json!({
                            "frame": frame, "value": value_at(frame)?,
                            "interp": "linear",
                        }),
                    );
                }
                notes.push(format!(
                    "segment {f0}..{f1} sampled to per-frame linear keys: clip \
                     linear rotation is slerp, F-Curve linear is componentwise"
                ));
            }
            "LINEAR" => {
                keys.insert(
                    f0,
                    serde_json::json!({
                        "frame": f0, "value": value_at(f0)?, "interp": "linear",
                    }),
                );
            }
            "BEZIER" => {
                let mut out_t: Vec<f64> = Vec::new();
                for index in curves.keys() {
                    let kp = point_at(*index, f0).unwrap();
                    out_t.push(3.0 * (kp.handle_right[1] - kp.co[1]) / dt);
                }
                let mut in_t: Vec<f64> = Vec::new();
                for index in curves.keys() {
                    let kp = point_at(*index, f1).unwrap();
                    in_t.push(3.0 * (kp.co[1] - kp.handle_left[1]) / dt);
                }
                if shape == Shape::Quat
                    && (out_t.iter().all(|c| *c == 0.0) || in_t.iter().all(|c| *c == 0.0))
                {
                    for frame in f0..f1 {
                        keys.insert(
                            frame,
                            serde_json::json!({
                                "frame": frame, "value": value_at(frame)?,
                                "interp": "linear",
                            }),
                        );
                    }
                    notes.push(format!(
                        "segment {f0}..{f1} sampled to per-frame linear keys: \
                         zero quaternion tangent (flat handle) is refused by \
                         the format"
                    ));
                    continue;
                }
                let (out_value, in_value) = match shape {
                    Shape::Scalar => (serde_json::json!(out_t[0]), serde_json::json!(in_t[0])),
                    Shape::Quat => (
                        serde_json::json!([out_t[1], out_t[2], out_t[3], out_t[0]]),
                        serde_json::json!([in_t[1], in_t[2], in_t[3], in_t[0]]),
                    ),
                    Shape::Vec3 => (serde_json::json!(out_t), serde_json::json!(in_t)),
                };
                keys.insert(
                    f0,
                    serde_json::json!({
                        "frame": f0, "value": value_at(f0)?,
                        "interp": "cubic", "out_tangent": out_value,
                    }),
                );
                pending_in.insert(f1, in_value);
            }
            other => {
                return Err(Refusal(format!("unhandled interpolation {other:?}")));
            }
        }
    }
    let last = *union.last().unwrap();
    if let std::collections::btree_map::Entry::Vacant(entry) = keys.entry(last) {
        entry.insert(serde_json::json!({
            "frame": last, "value": value_at(last)?, "interp": "step",
        }));
    }
    for (frame, in_t) in pending_in {
        if let Some(key) = keys.get_mut(&frame) {
            key["in_tangent"] = in_t;
        }
    }
    let mut ordered: Vec<Value> = keys.into_values().collect();
    if even {
        let first_index = *curves.keys().next().unwrap();
        for key in &mut ordered {
            let frame = key["frame"].as_i64().unwrap();
            if let Some(kp) = point_at(first_index, frame) {
                if let Some(mapped) = key_type_out(&kp.key_type) {
                    key["key_type"] = Value::String(mapped.to_string());
                }
            }
        }
    }
    if baked {
        notes.push("baked uneven/eased segments to per-frame linear keys".to_string());
    }
    Ok(ordered)
}

/// Rotation keys: negate any key whose quaternion flips
/// hemisphere against its predecessor (and its tangents with
/// it). Same rotations, one continuous representation.
fn hemisphere_continuity(keys: &mut [Value], notes: &mut Vec<String>, label: &str) {
    let mut flips = 0usize;
    let mut prev: Option<Vec<f64>> = None;
    for key in keys.iter_mut() {
        let value: Vec<f64> = key["value"]
            .as_array()
            .map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect())
            .unwrap_or_default();
        if let Some(prev_value) = &prev {
            let dot: f64 = prev_value.iter().zip(&value).map(|(a, b)| a * b).sum();
            if dot < 0.0 {
                key["value"] = serde_json::json!(value.iter().map(|c| -c).collect::<Vec<_>>());
                for field in ["in_tangent", "out_tangent"] {
                    if let Some(t) = key.get(field).and_then(Value::as_array) {
                        let neg: Vec<f64> = t.iter().map(|v| -v.as_f64().unwrap_or(0.0)).collect();
                        key[field] = serde_json::json!(neg);
                    }
                }
                flips += 1;
                prev = Some(value.iter().map(|c| -c).collect());
                continue;
            }
        }
        prev = Some(value);
    }
    if flips > 0 {
        notes.push(format!(
            "{label}: {flips} quaternion sign flips normalised for hemisphere \
             continuity"
        ));
    }
}

fn find_action<'a>(scene: &'a SceneDoc, name: &str) -> Option<&'a ActionDoc> {
    scene.actions.iter().find(|a| a.name == name)
}

fn bone_of<'a>(scene: &'a SceneDoc, name: &str) -> Option<&'a BoneDoc> {
    scene
        .armature
        .as_ref()?
        .bones
        .iter()
        .find(|b| b.name == name)
}

/// Convert the armature's active action (+ the body's shape
/// key action) into a working clip document. Returns the
/// document and the conversion notes (the op log carries
/// them too). A port of `action_to_clip`.
#[allow(clippy::too_many_arguments)]
pub fn action_to_clip(
    scene: &SceneDoc,
    binding: &RigBinding,
    name: &str,
    rig: &str,
    session: &str,
    loop_range: Option<(i64, i64)>,
    actor: &str,
) -> Result<(Value, Vec<String>)> {
    let mut notes: Vec<String> = Vec::new();
    let mut groups: Groups = BTreeMap::new();
    let arm_action = scene
        .animation
        .as_ref()
        .and_then(|a| a.active_action.as_deref())
        .and_then(|n| find_action(scene, n));
    group_curves(arm_action, &mut groups);
    let key_action = scene
        .body
        .as_ref()
        .and_then(|b| b.key_action.as_deref())
        .and_then(|n| find_action(scene, n));
    group_curves(key_action, &mut groups);
    if groups.is_empty() {
        return Err(Refusal(
            "no keyframed pose-bone or shape-key curves on the active actions".to_string(),
        ));
    }
    let mut all_frames: Vec<i64> = Vec::new();
    for curves in groups.values() {
        for fcurve in curves.values() {
            for kp in &fcurve.points {
                all_frames.push(int_frame(kp.co[0], "key")?);
            }
        }
    }
    let start = *all_frames.iter().min().unwrap();
    let end = *all_frames.iter().max().unwrap();
    let fps = scene.scene.fps;
    let base = scene.scene.fps_base;
    let rate = if (base - base.round()).abs() < 1e-6 {
        (fps, base.round() as i64)
    } else {
        (
            (fps as f64 * 1000.0).round() as i64,
            (base * 1000.0).round() as i64,
        )
    };
    let mut document = doc::new_document(name, rig, rate, start, end, loop_range);
    doc::append_op(
        &mut document,
        actor,
        session,
        &format!(
            "action->clip from action {} on rig {}",
            match arm_action {
                Some(a) => format!("'{}'", a.name),
                None => "None".to_string(),
            },
            binding.root_joint
        ),
    );
    let stashed: Option<Value> = arm_action
        .and_then(|a| a.stash.as_deref())
        .and_then(|s| serde_json::from_str(s).ok());

    let root = binding.root_joint.clone();
    let mut bad_locations: Vec<String> = Vec::new();
    for ((kind, bone_name, prop), curves) in &groups {
        if kind == "morph" {
            let keys = channel_keys_from_curves(curves, Shape::Scalar, &mut notes)?;
            doc::add_channel(&mut document, "morph", bone_name, "weight", keys)?;
            continue;
        }
        let bone = bone_of(scene, bone_name)
            .ok_or_else(|| Refusal(format!("action keys unknown bone '{bone_name}'")))?;
        match prop.as_str() {
            "rotation_quaternion" => {
                let mut keys = channel_keys_from_curves(curves, Shape::Quat, &mut notes)?;
                hemisphere_continuity(&mut keys, &mut notes, bone_name);
                doc::add_channel(&mut document, "joint", bone_name, "rotation", keys)?;
            }
            "rotation_euler" => {
                let mut keys = euler_channel_keys(scene, bone_name, curves)?;
                hemisphere_continuity(&mut keys, &mut notes, bone_name);
                doc::add_channel(&mut document, "joint", bone_name, "rotation", keys)?;
                notes.push(format!(
                    "{bone_name}: euler curves converted by sampling to linear \
                     quaternion keys"
                ));
            }
            "location" => {
                if *bone_name != root {
                    let mut any = false;
                    for fcurve in curves.values() {
                        for frame in start..=end {
                            let v = fcurve::evaluate(fcurve, frame as f64)?;
                            if v.abs() > 1e-9 {
                                any = true;
                            }
                        }
                    }
                    if any {
                        bad_locations.push(bone_name.clone());
                    }
                    continue;
                }
                let mut keys = channel_keys_from_curves(curves, Shape::Vec3, &mut notes)?;
                let rot = bone.mat3();
                for key in &mut keys {
                    let value: Vec<f64> = key["value"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| v.as_f64().unwrap())
                        .collect();
                    key["value"] = serde_json::json!(hips_location_to_clip(
                        binding,
                        bone,
                        [value[0], value[1], value[2]],
                    ));
                    for field in ["in_tangent", "out_tangent"] {
                        if let Some(t) = key.get(field).and_then(Value::as_array) {
                            let tv: Vec<f64> = t.iter().map(|v| v.as_f64().unwrap()).collect();
                            let rotated = mat3_mul_vec(&rot, [tv[0], tv[1], tv[2]]);
                            key[field] = serde_json::json!(blender_delta_to_gltf(rotated));
                        }
                    }
                }
                doc::add_channel(&mut document, "joint", bone_name, "translation", keys)?;
            }
            "scale" => {
                let keys = channel_keys_from_curves(curves, Shape::Vec3, &mut notes)?;
                doc::add_channel(&mut document, "joint", bone_name, "scale", keys)?;
            }
            _ => unreachable!(),
        }
    }
    if !bad_locations.is_empty() {
        bad_locations.sort();
        let names = bad_locations
            .iter()
            .map(|n| format!("'{n}'"))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(Refusal(format!(
            "location keys on non-root joints [{names}] — translation channels \
             are bound for the root joint ({root}) only (estate bind law); bake \
             those bones' motion into rotations or flatten by evaluation"
        )));
    }
    if let Some(stashed) = &stashed {
        document["shaders"] = stashed
            .get("shaders")
            .cloned()
            .unwrap_or(Value::Array(vec![]));
        let mut regen: BTreeMap<(String, String, String), Value> = BTreeMap::new();
        let mut regen_order: Vec<(String, String, String)> = Vec::new();
        for channel in document["channels"].as_array().unwrap() {
            let t = &channel["target"];
            let key = (
                t["kind"].as_str().unwrap().to_string(),
                t["name"].as_str().unwrap().to_string(),
                t["property"].as_str().unwrap().to_string(),
            );
            regen_order.push(key.clone());
            regen.insert(key, channel.clone());
        }
        let mut ordered: Vec<Value> = Vec::new();
        if let Some(schannels) = stashed.get("channels").and_then(Value::as_array) {
            for schannel in schannels {
                let t = &schannel["target"];
                let key = (
                    t["kind"].as_str().unwrap_or("").to_string(),
                    t["name"].as_str().unwrap_or("").to_string(),
                    t["property"].as_str().unwrap_or("").to_string(),
                );
                if let Some(channel) = regen.remove(&key) {
                    regen_order.retain(|k| *k != key);
                    ordered.push(channel);
                } else if t["kind"].as_str() == Some("parameter") {
                    ordered.push(schannel.clone());
                }
            }
        }
        for key in regen_order {
            if let Some(channel) = regen.remove(&key) {
                ordered.push(channel);
            }
        }
        document["channels"] = Value::Array(ordered);
    }
    for note in &notes {
        doc::append_op(&mut document, actor, session, note);
    }
    if let Some(stashed) = &stashed {
        if stash_matches(&document, stashed) {
            let mut out_notes = notes.clone();
            out_notes.push(
                "stash rule: regenerated document identical to source; source \
                 re-emitted verbatim"
                    .to_string(),
            );
            return Ok((stashed.clone(), out_notes));
        }
        let mut merged = stashed["op_log"].as_array().cloned().unwrap_or_default();
        merged.extend(document["op_log"].as_array().cloned().unwrap_or_default());
        for (i, entry) in merged.iter_mut().enumerate() {
            entry["seq"] = Value::from(i as i64);
        }
        document["op_log"] = Value::Array(merged);
    }
    Ok((document, notes))
}

fn euler_channel_keys(
    scene: &SceneDoc,
    bone_name: &str,
    curves: &BTreeMap<i64, FCurveDoc>,
) -> Result<Vec<Value>> {
    let mut frames: Vec<i64> = Vec::new();
    for fcurve in curves.values() {
        for kp in &fcurve.points {
            frames.push(int_frame(kp.co[0], "key")?);
        }
    }
    frames.sort_unstable();
    frames.dedup();
    let order = scene
        .armature
        .as_ref()
        .and_then(|a| {
            a.pose_rotation_modes
                .iter()
                .find(|(n, _)| n == bone_name)
                .map(|(_, m)| m.clone())
        })
        .unwrap_or_else(|| "XYZ".to_string());
    let mut keys = Vec::new();
    for frame in frames {
        let mut euler = [0.0; 3];
        for (i, slot) in euler.iter_mut().enumerate() {
            if let Some(fcurve) = curves.get(&(i as i64)) {
                *slot = fcurve::evaluate(fcurve, frame as f64)?;
            }
        }
        let quat = euler_to_quat(euler, &order);
        keys.push(serde_json::json!({
            "frame": frame, "value": quat, "interp": "linear",
        }));
    }
    Ok(keys)
}

/// The bench's keying discipline: place every Bezier
/// handle's frame coordinate at its segment third, keeping
/// the handle values. Returns the number of handles moved.
/// A port of `settle_handles_thirds`, over the neutral
/// document.
pub fn settle_handles_thirds(action: &mut ActionDoc) -> usize {
    let mut moved = 0usize;
    for fcurve in &mut action.fcurves {
        let points = &mut fcurve.points;
        let n = points.len();
        for i in 0..n {
            if points[i].interpolation != "BEZIER" {
                continue;
            }
            if i + 1 < n {
                let dt = points[i + 1].co[0] - points[i].co[0];
                let want = points[i].co[0] + dt / 3.0;
                if (points[i].handle_right[0] - want).abs() > 1e-6 {
                    points[i].handle_right[0] = want;
                    moved += 1;
                }
            }
            if i > 0 {
                let dt = points[i].co[0] - points[i - 1].co[0];
                let want = points[i].co[0] - dt / 3.0;
                if (points[i].handle_left[0] - want).abs() > 1e-6 {
                    points[i].handle_left[0] = want;
                    moved += 1;
                }
            }
        }
    }
    moved
}

// ----------------------------------------------------------------
// Action writing (clip -> build document)
// ----------------------------------------------------------------

/// A clip channel's keys with sparse linear rotation
/// segments expanded to per-frame slerp samples (Appendix C
/// evaluation via the estate runtime evaluator).
pub fn expand_linear_rotation(keys: &[Value]) -> Result<Vec<Value>> {
    use torogao_runtime::clip_eval::{ClipChannel, ClipInterp, ClipKey, ClipProperty};
    let to_clip_key = |k: &Value| -> ClipKey {
        let value: Vec<f64> = k["value"]
            .as_array()
            .map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect())
            .unwrap_or_default();
        let tangent = |field: &str| -> Option<Vec<f64>> {
            k.get(field)
                .and_then(Value::as_array)
                .map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect())
        };
        ClipKey {
            frame: k["frame"].as_i64().unwrap_or(0),
            value,
            interp: match k["interp"].as_str() {
                Some("step") => ClipInterp::Step,
                Some("cubic") => ClipInterp::Cubic,
                _ => ClipInterp::Linear,
            },
            in_tangent: tangent("in_tangent"),
            out_tangent: tangent("out_tangent"),
        }
    };
    let mut out: Vec<Value> = Vec::new();
    for (i, key) in keys.iter().enumerate() {
        out.push(key.clone());
        if key["interp"].as_str() == Some("linear") && i + 1 < keys.len() {
            let nxt = &keys[i + 1];
            let channel = ClipChannel {
                target_id: "joint::rotation".to_string(),
                property: ClipProperty::Rotation,
                keys: vec![to_clip_key(key), to_clip_key(nxt)],
            };
            let f0 = key["frame"].as_i64().unwrap_or(0);
            let f1 = nxt["frame"].as_i64().unwrap_or(0);
            for frame in (f0 + 1)..f1 {
                let value = torogao_runtime::clip_eval::evaluate_channel(&channel, frame);
                out.push(serde_json::json!({
                    "frame": frame, "value": value, "interp": "linear",
                }));
            }
        }
    }
    Ok(out)
}

fn numbers_close(a: &Value, b: &Value, tol: f64) -> bool {
    match (a, b) {
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y.iter())
                    .all(|(u, v)| numbers_close(u, v, tol))
        }
        (Value::Number(x), Value::Number(y)) => {
            (x.as_f64().unwrap_or(0.0) - y.as_f64().unwrap_or(0.0)).abs() <= tol
        }
        _ => doc::json_equal(a, b),
    }
}

/// The stash comparison: same targets in the same order;
/// keys equal in frame/interp/key_type; values and tangents
/// equal within the Tier 2 band. Linear rotation segments
/// are compared after slerp expansion.
pub fn channels_match(a: &[Value], b: &[Value]) -> Result<bool> {
    if a.len() != b.len() {
        return Ok(false);
    }
    for (chan_a, chan_b) in a.iter().zip(b.iter()) {
        if !doc::json_equal(&chan_a["target"], &chan_b["target"]) {
            return Ok(false);
        }
        let keys_a_raw = chan_a["keys"].as_array().cloned().unwrap_or_default();
        let keys_b_raw = chan_b["keys"].as_array().cloned().unwrap_or_default();
        let (keys_a, keys_b) = if chan_a["target"]["property"].as_str() == Some("rotation") {
            (
                expand_linear_rotation(&keys_a_raw)?,
                expand_linear_rotation(&keys_b_raw)?,
            )
        } else {
            (keys_a_raw, keys_b_raw)
        };
        if keys_a.len() != keys_b.len() {
            return Ok(false);
        }
        for (key_a, key_b) in keys_a.iter().zip(keys_b.iter()) {
            let type_a = key_a
                .get("key_type")
                .and_then(Value::as_str)
                .unwrap_or("keyframe");
            let type_b = key_b
                .get("key_type")
                .and_then(Value::as_str)
                .unwrap_or("keyframe");
            if key_a["frame"] != key_b["frame"]
                || key_a["interp"] != key_b["interp"]
                || type_a != type_b
            {
                return Ok(false);
            }
            for field in ["value", "in_tangent", "out_tangent"] {
                let (in_a, in_b) = (key_a.get(field), key_b.get(field));
                if in_a.is_some() != in_b.is_some() {
                    return Ok(false);
                }
                if let (Some(x), Some(y)) = (in_a, in_b) {
                    if !numbers_close(x, y, 1e-6) {
                        return Ok(false);
                    }
                }
            }
        }
    }
    Ok(true)
}

pub fn stash_matches(document: &Value, stashed: &Value) -> bool {
    const KEYS: [&str; 7] = ["format", "name", "rig", "rate", "range", "loop", "shaders"];
    KEYS.iter().all(|k| {
        doc::json_equal(
            document.get(k).unwrap_or(&Value::Null),
            stashed.get(k).unwrap_or(&Value::Null),
        )
    }) && {
        let a = document["channels"].as_array().cloned().unwrap_or_default();
        let b = stashed["channels"].as_array().cloned().unwrap_or_default();
        channels_match(&a, &b).unwrap_or(false)
    }
}

struct Row {
    frame: i64,
    value: f64,
    interp: String,
    key_type: Option<String>,
    in_t: Option<f64>,
    out_t: Option<f64>,
}

fn key_rows(channel: &Value, component: usize) -> Vec<Row> {
    let mut rows = Vec::new();
    for key in channel["keys"].as_array().cloned().unwrap_or_default() {
        let comp = |v: &Value| -> f64 {
            match v {
                Value::Array(a) => a[component].as_f64().unwrap_or(0.0),
                other => other.as_f64().unwrap_or(0.0),
            }
        };
        let tangent = |field: &str| -> Option<f64> { key.get(field).map(comp) };
        rows.push(Row {
            frame: key["frame"].as_i64().unwrap_or(0),
            value: comp(&key["value"]),
            interp: key["interp"].as_str().unwrap_or("step").to_string(),
            key_type: key
                .get("key_type")
                .and_then(Value::as_str)
                .and_then(key_type_in)
                .map(str::to_string),
            in_t: tangent("in_tangent"),
            out_t: tangent("out_tangent"),
        });
    }
    rows
}

fn rows_to_curve(data_path: &str, index: i64, group: &str, rows: &[Row]) -> BuildCurve {
    let mut points = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let (interpolation, handle_left, handle_right) = match row.interp.as_str() {
            "cubic" => {
                let mut hl = None;
                let mut hr = None;
                if let (Some(out_t), Some(next)) = (row.out_t, rows.get(i + 1)) {
                    let dt = (next.frame - row.frame) as f64;
                    hr = Some([row.frame as f64 + dt / 3.0, row.value + out_t * dt / 3.0]);
                }
                if let (Some(in_t), Some(prev)) =
                    (row.in_t, if i > 0 { Some(&rows[i - 1]) } else { None })
                {
                    let dt = (row.frame - prev.frame) as f64;
                    hl = Some([row.frame as f64 - dt / 3.0, row.value - in_t * dt / 3.0]);
                }
                ("BEZIER", hl, hr)
            }
            "linear" => ("LINEAR", None, None),
            _ => ("CONSTANT", None, None),
        };
        points.push(BuildPoint {
            frame: row.frame as f64,
            value: row.value,
            interpolation: interpolation.to_string(),
            key_type: row.key_type.clone(),
            handle_left,
            handle_right,
        });
    }
    BuildCurve {
        data_path: data_path.to_string(),
        array_index: index,
        group: group.to_string(),
        points,
    }
}

/// Build the bridge build document from a clip document: an
/// armature action for joint channels, a shape-key action
/// for morph channels. A port of `clip_to_action`.
pub fn clip_to_action(
    document: &Value,
    scene: &SceneDoc,
    binding: &RigBinding,
    action_name: Option<&str>,
) -> Result<BuildDoc> {
    let channels = document["channels"]
        .as_array()
        .ok_or_else(|| Refusal("clip document has no channels".to_string()))?;
    for channel in channels {
        let target = &channel["target"];
        let (kind, cname) = (
            target["kind"].as_str().unwrap_or(""),
            target["name"].as_str().unwrap_or(""),
        );
        if kind == "joint" && !binding.joint_names.iter().any(|j| j == cname) {
            return Err(Refusal(format!(
                "clip names joint '{cname}', not on this rig"
            )));
        }
        if kind == "morph"
            && !binding.morph_names.is_empty()
            && !binding.morph_names.iter().any(|m| m == cname)
        {
            return Err(Refusal(format!(
                "clip names morph '{cname}', not on this rig"
            )));
        }
    }
    let name = action_name
        .map(str::to_string)
        .unwrap_or_else(|| document["name"].as_str().unwrap_or("").to_string());
    let stash = serde_json::to_string(document)
        .map_err(|e| Refusal(format!("cannot serialise stash: {e}")))?;
    let armature = scene
        .armature
        .as_ref()
        .ok_or_else(|| Refusal("the scene has no armature".to_string()))?;
    let mut arm_action = BuildAction {
        name: name.clone(),
        id_type: "OBJECT".to_string(),
        slot_name: armature.object.clone(),
        stash: Some(stash.clone()),
        fcurves: vec![],
    };
    let mut key_action: Option<BuildAction> = None;
    let mut quaternion_bones: Vec<String> = Vec::new();

    for channel in channels {
        let target = &channel["target"];
        let (kind, cname, prop) = (
            target["kind"].as_str().unwrap_or(""),
            target["name"].as_str().unwrap_or(""),
            target["property"].as_str().unwrap_or(""),
        );
        if kind == "parameter" {
            continue;
        }
        if kind == "morph" {
            let body = scene.body.as_ref().ok_or_else(|| {
                Refusal("clip has morph channels but no shape-keyed body was given".to_string())
            })?;
            if key_action.is_none() {
                key_action = Some(BuildAction {
                    name: format!("{name} Keys"),
                    id_type: "KEY".to_string(),
                    slot_name: body.key_block_name.clone(),
                    stash: Some(stash.clone()),
                    fcurves: vec![],
                });
            }
            let path = format!("key_blocks[\"{cname}\"].value");
            let rows = key_rows(channel, 0);
            key_action
                .as_mut()
                .unwrap()
                .fcurves
                .push(rows_to_curve(&path, 0, cname, &rows));
            continue;
        }
        match prop {
            "rotation" => {
                let path = format!("pose.bones[\"{cname}\"].rotation_quaternion");
                let raw_keys = channel["keys"].as_array().cloned().unwrap_or_default();
                let expanded = expand_linear_rotation(&raw_keys)?;
                let expanded_channel = serde_json::json!({
                    "target": target.clone(), "keys": expanded,
                });
                for (bl_index, clip_comp) in [(0usize, 3usize), (1, 0), (2, 1), (3, 2)] {
                    let rows = key_rows(&expanded_channel, clip_comp);
                    arm_action
                        .fcurves
                        .push(rows_to_curve(&path, bl_index as i64, cname, &rows));
                }
                quaternion_bones.push(cname.to_string());
            }
            "translation" => {
                if cname != binding.root_joint {
                    return Err(Refusal(format!(
                        "clip carries a translation channel for non-root joint \
                         '{cname}'; translation binds for the root joint ({}) only",
                        binding.root_joint
                    )));
                }
                let bone = bone_of(scene, cname).ok_or_else(|| {
                    Refusal(format!("clip names bone '{cname}' absent from the scene"))
                })?;
                let path = format!("pose.bones[\"{cname}\"].location");
                let rinv = mat3_inverse(&bone.mat3());
                let mut rows_by_comp: [Vec<Row>; 3] = [Vec::new(), Vec::new(), Vec::new()];
                for key in channel["keys"].as_array().cloned().unwrap_or_default() {
                    let value: Vec<f64> = key["value"]
                        .as_array()
                        .map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect())
                        .unwrap_or_default();
                    let loc = clip_to_hips_location(binding, bone, [value[0], value[1], value[2]]);
                    let conv_t = |t: Option<&Value>, comp: usize| -> Option<f64> {
                        t.map(|v| {
                            let tv: Vec<f64> = v
                                .as_array()
                                .map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect())
                                .unwrap_or_default();
                            let rotated =
                                mat3_mul_vec(&rinv, gltf_delta_to_blender([tv[0], tv[1], tv[2]]));
                            rotated[comp]
                        })
                    };
                    for comp in 0..3 {
                        rows_by_comp[comp].push(Row {
                            frame: key["frame"].as_i64().unwrap_or(0),
                            value: loc[comp],
                            interp: key["interp"].as_str().unwrap_or("step").to_string(),
                            key_type: key
                                .get("key_type")
                                .and_then(Value::as_str)
                                .and_then(key_type_in)
                                .map(str::to_string),
                            in_t: conv_t(key.get("in_tangent"), comp),
                            out_t: conv_t(key.get("out_tangent"), comp),
                        });
                    }
                }
                for (comp, rows) in rows_by_comp.iter().enumerate() {
                    arm_action
                        .fcurves
                        .push(rows_to_curve(&path, comp as i64, cname, rows));
                }
            }
            "scale" => {
                let path = format!("pose.bones[\"{cname}\"].scale");
                for comp in 0..3 {
                    let rows = key_rows(channel, comp);
                    arm_action
                        .fcurves
                        .push(rows_to_curve(&path, comp as i64, cname, &rows));
                }
            }
            _ => {}
        }
    }
    let mut actions = vec![arm_action];
    if let Some(ka) = key_action {
        actions.push(ka);
    }
    Ok(BuildDoc {
        format: BUILD_FORMAT.to_string(),
        actions,
        armature_object: armature.object.clone(),
        body_object: scene.body.as_ref().map(|b| b.object.clone()),
        quaternion_bones,
        mark_assets: vec![],
    })
}

/// Import a one-frame clip as a pose asset: the same build
/// document, with the asset marks named.
pub fn clip_to_pose_asset(
    document: &Value,
    scene: &SceneDoc,
    binding: &RigBinding,
) -> Result<BuildDoc> {
    let start = document["range"]["start"].as_i64().unwrap_or(0);
    let end = document["range"]["end"].as_i64().unwrap_or(0);
    if start != end {
        return Err(Refusal(format!(
            "a pose asset clip spans exactly one frame; this clip spans \
             {start}..{end}"
        )));
    }
    let mut build = clip_to_action(document, scene, binding, None)?;
    let description = format!(
        "Torogao pose asset from clip {}",
        document["name"].as_str().unwrap_or("")
    );
    build.mark_assets = build
        .actions
        .iter()
        .map(|a| (a.name.clone(), description.clone()))
        .collect();
    Ok(build)
}

// ----------------------------------------------------------------
// Evaluated flatten (from bridge samples)
// ----------------------------------------------------------------

/// The NLA strip layout as provenance lines for the
/// flattened clip's op log.
pub fn strip_layout_lines(scene: &SceneDoc) -> Vec<String> {
    let mut lines = Vec::new();
    let Some(animation) = &scene.animation else {
        return lines;
    };
    for track in &animation.tracks {
        for strip in &track.strips {
            let action = match &strip.action {
                Some(a) => format!("'{a}'"),
                None => "None".to_string(),
            };
            lines.push(format!(
                "nla {}/{} act={} {}..{} {} inf={:.2} mute={} tmute={} solo={}",
                track.name,
                strip.name,
                action,
                strip.frame_start as i64,
                strip.frame_end as i64,
                strip.blend_type,
                strip.influence,
                if strip.mute { "True" } else { "False" },
                if track.mute { "True" } else { "False" },
                if track.solo { "True" } else { "False" },
            ));
        }
    }
    lines
}

/// Sample the evaluated pose at every frame and write
/// linear keys — from the bridge's evaluated samples (the
/// scene route: Blender evaluated the stack). A port of
/// `flatten_evaluated`.
#[allow(clippy::too_many_arguments)]
pub fn flatten_from_samples(
    scene: &SceneDoc,
    samples: &SampleDoc,
    binding: &RigBinding,
    name: &str,
    rig: &str,
    session: &str,
    loop_range: Option<(i64, i64)>,
    actor: &str,
) -> Result<Value> {
    let start = samples.frames.first().map(|f| f.frame).unwrap_or(0);
    let end = samples.frames.last().map(|f| f.frame).unwrap_or(0);
    let rate = (scene.scene.fps, scene.scene.fps_base.round() as i64);
    let mut document = doc::new_document(name, rig, rate, start, end, loop_range);
    doc::append_op(
        &mut document,
        actor,
        session,
        &format!("evaluated flatten of the nla stack, frames {start}..{end}"),
    );
    for line in strip_layout_lines(scene) {
        doc::append_op(&mut document, actor, session, &line);
    }
    assemble_flatten(
        &mut document,
        scene,
        binding,
        samples.frames.iter().map(|f| {
            let rots: Vec<(String, [f64; 4])> = f
                .bones
                .iter()
                .map(|b| (b.name.clone(), b.basis_quat))
                .collect();
            let root_loc = f
                .bones
                .iter()
                .find(|b| b.name == binding.root_joint)
                .map(|b| b.basis_translation);
            (f.frame, rots, root_loc, f.morphs.clone())
        }),
    )?;
    Ok(document)
}

/// The flatten's channel assembly, shared by the sampled
/// route and the native NLA evaluation route: rotation keys
/// for every pose bone (in armature order), the root
/// translation, and every morph channel that moves.
pub fn assemble_flatten(
    document: &mut Value,
    scene: &SceneDoc,
    binding: &RigBinding,
    frames: impl Iterator<
        Item = (
            i64,
            Vec<(String, [f64; 4])>,
            Option<[f64; 3]>,
            Vec<(String, f64)>,
        ),
    >,
) -> Result<()> {
    let frames: Vec<_> = frames.collect();
    let armature = scene
        .armature
        .as_ref()
        .ok_or_else(|| Refusal("the scene has no armature".to_string()))?;
    let root = &binding.root_joint;
    let mut rot_keys: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut trans_keys: Vec<Value> = Vec::new();
    let mut morph_keys: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    if let Some(body) = &scene.body {
        for name in body.shape_keys.iter().skip(1) {
            morph_keys.insert(name.clone(), Vec::new());
        }
    }
    for (frame, rots, root_loc, morphs) in &frames {
        for (bone_name, quat) in rots {
            rot_keys
                .entry(bone_name.clone())
                .or_default()
                .push(serde_json::json!({
                    "frame": frame, "value": quat, "interp": "linear",
                }));
        }
        if let (Some(loc), Some(bone)) = (root_loc, bone_of(scene, root)) {
            trans_keys.push(serde_json::json!({
                "frame": frame,
                "value": hips_location_to_clip(binding, bone, *loc),
                "interp": "linear",
            }));
        }
        for (morph_name, value) in morphs {
            if let Some(rows) = morph_keys.get_mut(morph_name) {
                rows.push(serde_json::json!({
                    "frame": frame, "value": value, "interp": "linear",
                }));
            }
        }
    }
    for bone in &armature.bones {
        if let Some(mut keys) = rot_keys.remove(&bone.name) {
            let mut sink: Vec<String> = Vec::new();
            hemisphere_continuity(&mut keys, &mut sink, &bone.name);
            doc::add_channel(document, "joint", &bone.name, "rotation", keys)?;
        }
    }
    doc::add_channel(document, "joint", root, "translation", trans_keys)?;
    for (morph_name, keys) in morph_keys {
        if keys
            .iter()
            .any(|k| k["value"].as_f64().map(|v| v.abs() > 1e-9).unwrap_or(false))
        {
            doc::add_channel(document, "morph", &morph_name, "weight", keys)?;
        }
    }
    Ok(())
}
