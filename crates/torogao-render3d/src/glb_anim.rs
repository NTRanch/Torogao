//! GLB-embedded animation sampling (consumer-coverage
//! tranche 3, census class 8 cure for torogao): the loader
//! in [`crate::model`] decodes documents, skins and meshes
//! for stills; this module decodes the document's
//! `animations` array and samples its channels against the
//! loaded skin, so an animated GLB produces posed frames
//! through the engine's own deterministic evaluation (pure
//! functions of the document bytes and the sample time — no
//! wall clock anywhere).
//!
//! Semantics follow glTF 2.0: a channel's sampled TRS
//! REPLACES the target node's rest TRS component (absolute
//! locals, unlike the arc pose layer's offset rule in
//! [`crate::pose`], which is a motion-clip binding rule and
//! does not apply here). Joint matrices are
//! `world * inverse_bind` in skin order, the same product
//! the still path renders from.
//!
//! Named limits:
//! - Cubic-spline rotation channels are evaluated
//!   component-wise as Hermite curves and the result is
//!   normalized (glTF leaves cubic rotation interpolation
//!   to the implementation in the same way); translation,
//!   scale and weight channels are exact Hermite.
//! - Morph weights are sampled per target node and returned
//!   by [`GlbAnimation::sample`]; turning them into per-mesh
//!   weights is the caller's binding (mesh lookup by node),
//!   exactly as [`crate::pose::mesh_weights`] binds clip
//!   channels by name.
//! - A channel whose sampler times are not strictly
//!   increasing, whose output count does not match its
//!   input count (times three for cubic splines), or whose
//!   target node is out of range is a typed refusal at load
//!   time — never a silent drop.

use crate::error::RenderError;
use crate::math::{Mat4, Quat, V3};
use crate::model::Model;

/// Maximum animations decoded from one document.
pub const ANIMATIONS_MAX: usize = 256;
/// Maximum channels decoded across all animations.
pub const CHANNELS_MAX: usize = 4096;
/// Maximum keys in one channel.
pub const KEYS_PER_CHANNEL_MAX: usize = 36000;

/// A channel's interpolation mode (glTF sampler
/// `interpolation`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlbInterpolation {
    /// Hold the earlier key's value.
    Step,
    /// Lerp (slerp for rotations).
    Linear,
    /// Hermite with the sampler's stored tangents.
    CubicSpline,
}

/// The animated property a channel targets (glTF channel
/// target `path`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlbPath {
    /// Node translation (vec3 per key).
    Translation,
    /// Node rotation (quaternion per key).
    Rotation,
    /// Node scale (vec3 per key).
    Scale,
    /// Morph target weights (one scalar per target per key).
    Weights,
}

/// One decoded animation channel: sampler times in seconds
/// and per-key values. For TRS paths each value row is the
/// property's components (3, 4, 3). For [`GlbPath::Weights`]
/// each row holds one scalar per morph target of the
/// target node's mesh. For cubic splines the stored rows
/// are the value rows only; tangents ride in
/// `in_tangents` / `out_tangents` in the same layout.
#[derive(Debug, Clone, PartialEq)]
pub struct GlbChannel {
    /// Target node index in the document.
    pub node: usize,
    /// Animated property.
    pub path: GlbPath,
    /// Sampler interpolation.
    pub interpolation: GlbInterpolation,
    /// Key times in seconds, strictly increasing.
    pub times: Vec<f64>,
    /// Per-key values (see the type docs).
    pub values: Vec<Vec<f64>>,
    /// Cubic in-tangents per key (empty unless cubic).
    pub in_tangents: Vec<Vec<f64>>,
    /// Cubic out-tangents per key (empty unless cubic).
    pub out_tangents: Vec<Vec<f64>>,
}

/// One decoded GLB animation.
#[derive(Debug, Clone, PartialEq)]
pub struct GlbAnimation {
    /// Animation name (empty when the document omits it).
    pub name: String,
    /// Channels in document order.
    pub channels: Vec<GlbChannel>,
    /// Last key time across channels, in seconds.
    pub duration: f64,
}

/// One node's sampled pose at one instant: only the
/// components some channel drives are present; the rest
/// fall back to the node's rest transform at composition.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeSample {
    /// Node index in the document.
    pub node: usize,
    /// Sampled translation, when a channel drives it.
    pub translation: Option<[f64; 3]>,
    /// Sampled rotation (unit quaternion), when driven.
    pub rotation: Option<[f64; 4]>,
    /// Sampled scale, when driven.
    pub scale: Option<[f64; 3]>,
    /// Sampled morph weights, when driven.
    pub weights: Option<Vec<f64>>,
}

/// Decode every animation in a GLB's bytes. A document
/// with no `animations` array yields an empty vector —
/// that is a fact about the document, not an error.
pub fn load_glb_animations(bytes: &[u8]) -> Result<Vec<GlbAnimation>, RenderError> {
    let (document, buffers, _images) =
        gltf::import_slice(bytes).map_err(|e| RenderError::GltfParse(e.to_string()))?;
    let mut animations = Vec::new();
    let mut channel_budget = CHANNELS_MAX;
    for animation in document.animations() {
        if animations.len() >= ANIMATIONS_MAX {
            return Err(RenderError::Document(format!(
                "document carries more than {ANIMATIONS_MAX} animations"
            )));
        }
        let mut channels = Vec::new();
        for channel in animation.channels() {
            if channel_budget == 0 {
                return Err(RenderError::Document(format!(
                    "document carries more than {CHANNELS_MAX} animation channels"
                )));
            }
            channel_budget -= 1;
            channels.push(read_channel(&document, &buffers, &channel)?);
        }
        let duration = channels
            .iter()
            .filter_map(|c| c.times.last())
            .fold(0.0_f64, |a, b| a.max(*b));
        animations.push(GlbAnimation {
            name: animation.name().unwrap_or("").to_string(),
            channels,
            duration,
        });
    }
    Ok(animations)
}

fn read_channel(
    document: &gltf::Document,
    buffers: &[gltf::buffer::Data],
    channel: &gltf::animation::Channel,
) -> Result<GlbChannel, RenderError> {
    let target = channel.target();
    let node = target.node().index();
    if node >= document.nodes().len() {
        return Err(RenderError::Document(format!(
            "animation channel targets node {node}, out of range"
        )));
    }
    let path = match target.property() {
        gltf::animation::Property::Translation => GlbPath::Translation,
        gltf::animation::Property::Rotation => GlbPath::Rotation,
        gltf::animation::Property::Scale => GlbPath::Scale,
        gltf::animation::Property::MorphTargetWeights => GlbPath::Weights,
    };
    let sampler = channel.sampler();
    let interpolation = match sampler.interpolation() {
        gltf::animation::Interpolation::Step => GlbInterpolation::Step,
        gltf::animation::Interpolation::Linear => GlbInterpolation::Linear,
        gltf::animation::Interpolation::CubicSpline => GlbInterpolation::CubicSpline,
    };
    let times_f32 = crate::accessor::read_f64s(document, buffers, &sampler.input())?;
    if times_f32.is_empty() || times_f32.len() > KEYS_PER_CHANNEL_MAX {
        return Err(RenderError::Document(format!(
            "animation channel on node {node} has {} keys, outside 1..={KEYS_PER_CHANNEL_MAX}",
            times_f32.len()
        )));
    }
    let times: Vec<f64> = times_f32;
    for pair in times.windows(2) {
        if pair[1] <= pair[0] {
            return Err(RenderError::Document(format!(
                "animation channel on node {node} has non-increasing sampler times"
            )));
        }
    }
    let flat = crate::accessor::read_f64s(document, buffers, &sampler.output())?;
    let components = match path {
        GlbPath::Translation | GlbPath::Scale => 3,
        GlbPath::Rotation => 4,
        GlbPath::Weights => {
            // One scalar per morph target of the node's mesh;
            // the row width is derived from the output size.
            let keys = times.len();
            let stride = if interpolation == GlbInterpolation::CubicSpline {
                3 * keys
            } else {
                keys
            };
            if stride == 0 || flat.len() % stride != 0 || flat.len() / stride == 0 {
                return Err(RenderError::Document(format!(
                    "weights channel on node {node}: output size {} does not \
                     divide into per-key rows over {keys} keys",
                    flat.len()
                )));
            }
            flat.len() / stride
        }
    };
    let rows_per_key = if interpolation == GlbInterpolation::CubicSpline {
        3
    } else {
        1
    };
    let expected = times.len() * rows_per_key * components;
    if flat.len() != expected {
        return Err(RenderError::Document(format!(
            "animation channel on node {node}: output carries {} components, \
             expected {expected} for {} keys",
            flat.len(),
            times.len()
        )));
    }
    let row = |key: usize, slot: usize| -> Vec<f64> {
        let base = (key * rows_per_key + slot) * components;
        flat[base..base + components].to_vec()
    };
    let mut values = Vec::with_capacity(times.len());
    let mut in_tangents = Vec::new();
    let mut out_tangents = Vec::new();
    for key in 0..times.len() {
        if interpolation == GlbInterpolation::CubicSpline {
            in_tangents.push(row(key, 0));
            values.push(row(key, 1));
            out_tangents.push(row(key, 2));
        } else {
            values.push(row(key, 0));
        }
    }
    Ok(GlbChannel {
        node,
        path,
        interpolation,
        times,
        values,
        in_tangents,
        out_tangents,
    })
}

impl GlbAnimation {
    /// Sample every channel at `time_seconds`, clamped to
    /// each channel's key range. One [`NodeSample`] per
    /// targeted node, in first-channel order; a node driven
    /// by several channels merges into one sample.
    pub fn sample(&self, time_seconds: f64) -> Vec<NodeSample> {
        assert!(time_seconds.is_finite(), "sample time must be finite");
        let mut out: Vec<NodeSample> = Vec::new();
        for channel in &self.channels {
            let value = sample_channel(channel, time_seconds);
            let slot = match out.iter_mut().find(|s| s.node == channel.node) {
                Some(slot) => slot,
                None => {
                    out.push(NodeSample {
                        node: channel.node,
                        translation: None,
                        rotation: None,
                        scale: None,
                        weights: None,
                    });
                    out.last_mut().expect("just pushed")
                }
            };
            match channel.path {
                GlbPath::Translation => slot.translation = Some(to3(&value)),
                GlbPath::Rotation => slot.rotation = Some(to4(&value)),
                GlbPath::Scale => slot.scale = Some(to3(&value)),
                GlbPath::Weights => slot.weights = Some(value),
            }
        }
        out
    }
}

fn to3(value: &[f64]) -> [f64; 3] {
    assert_eq!(value.len(), 3, "vec3 channel row width");
    [value[0], value[1], value[2]]
}

fn to4(value: &[f64]) -> [f64; 4] {
    assert_eq!(value.len(), 4, "quaternion channel row width");
    [value[0], value[1], value[2], value[3]]
}

/// Sample one channel at a clamped time.
fn sample_channel(channel: &GlbChannel, time_seconds: f64) -> Vec<f64> {
    let times = &channel.times;
    let last = times.len() - 1;
    if time_seconds <= times[0] {
        return channel.values[0].clone();
    }
    if time_seconds >= times[last] {
        return channel.values[last].clone();
    }
    let mut index = 0;
    while times[index + 1] <= time_seconds {
        index += 1;
    }
    let span = times[index + 1] - times[index];
    let t = (time_seconds - times[index]) / span;
    match channel.interpolation {
        GlbInterpolation::Step => channel.values[index].clone(),
        GlbInterpolation::Linear => {
            if channel.path == GlbPath::Rotation {
                let a = Quat::from_array(to4(&channel.values[index]));
                let b = Quat::from_array(to4(&channel.values[index + 1]));
                let q = Quat::slerp(a, b, t);
                vec![q.x, q.y, q.z, q.w]
            } else {
                channel.values[index]
                    .iter()
                    .zip(channel.values[index + 1].iter())
                    .map(|(a, b)| a + (b - a) * t)
                    .collect()
            }
        }
        GlbInterpolation::CubicSpline => {
            let a = &channel.values[index];
            let b = &channel.values[index + 1];
            let m0 = &channel.out_tangents[index];
            let m1 = &channel.in_tangents[index + 1];
            let (t2, t3) = (t * t, t * t * t);
            let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
            let h10 = t3 - 2.0 * t2 + t;
            let h01 = -2.0 * t3 + 3.0 * t2;
            let h11 = t3 - t2;
            let mut value: Vec<f64> = (0..a.len())
                .map(|i| h00 * a[i] + h10 * span * m0[i] + h01 * b[i] + h11 * span * m1[i])
                .collect();
            if channel.path == GlbPath::Rotation {
                let q = Quat::from_array(to4(&value)).normalized();
                value = vec![q.x, q.y, q.z, q.w];
            }
            value
        }
    }
}

/// Joint matrices for the model's rest (setup) pose:
/// `world * inverse_bind` in skin order, no animation.
pub fn setup_joint_matrices(model: &Model) -> Result<Vec<Mat4>, RenderError> {
    joint_matrices_with_samples(model, &[])
}

/// Joint matrices with an animation sampled at
/// `time_seconds` applied over the rest pose: sampled TRS
/// components replace the rest components of their nodes
/// (glTF absolute-local semantics), then worlds compose
/// parents-first and multiply by the inverse bind matrices.
pub fn animated_joint_matrices(
    model: &Model,
    animation: &GlbAnimation,
    time_seconds: f64,
) -> Result<Vec<Mat4>, RenderError> {
    let samples = animation.sample(time_seconds);
    joint_matrices_with_samples(model, &samples)
}

fn joint_matrices_with_samples(
    model: &Model,
    samples: &[NodeSample],
) -> Result<Vec<Mat4>, RenderError> {
    let mut locals: Vec<Mat4> = model.nodes.iter().map(|n| n.local).collect();
    for sample in samples {
        let node = &model.nodes[sample.node];
        let translation = sample.translation.unwrap_or(node.translation);
        let rotation = sample.rotation.unwrap_or(node.rotation);
        let scale = sample.scale.unwrap_or(node.scale);
        locals[sample.node] = Mat4::from_trs(translation, rotation, scale);
    }
    // Parents-first order via an explicit stack (no
    // recursion over document depth).
    let mut order: Vec<usize> = Vec::with_capacity(model.nodes.len());
    let mut done = vec![false; model.nodes.len()];
    for start in 0..model.nodes.len() {
        if done[start] {
            continue;
        }
        let mut stack = vec![start];
        while let Some(node) = stack.pop() {
            if done[node] {
                continue;
            }
            match model.nodes[node].parent {
                Some(parent) if !done[parent] => {
                    stack.push(node);
                    stack.push(parent);
                }
                _ => {
                    done[node] = true;
                    order.push(node);
                }
            }
        }
    }
    if order.len() != model.nodes.len() {
        return Err(RenderError::Document(
            "node hierarchy contains a cycle".to_string(),
        ));
    }
    let mut worlds = vec![Mat4::IDENTITY; model.nodes.len()];
    for &node in &order {
        worlds[node] = match model.nodes[node].parent {
            Some(parent) => worlds[parent].multiply(locals[node]),
            None => locals[node],
        };
    }
    Ok(model
        .skin
        .joints
        .iter()
        .enumerate()
        .map(|(joint, &node)| worlds[node].multiply(model.skin.inverse_bind[joint]))
        .collect())
}

/// The world-space origin of a joint under a sampled pose
/// (the translation column of its world matrix before the
/// inverse bind is applied) — the probe surface's summary
/// of a pose, handy for gates that check a joint moved.
pub fn joint_world_origin(
    model: &Model,
    animation: &GlbAnimation,
    time_seconds: f64,
    joint: usize,
) -> Result<V3, RenderError> {
    let samples = animation.sample(time_seconds);
    let mut locals: Vec<Mat4> = model.nodes.iter().map(|n| n.local).collect();
    for sample in &samples {
        let node = &model.nodes[sample.node];
        locals[sample.node] = Mat4::from_trs(
            sample.translation.unwrap_or(node.translation),
            sample.rotation.unwrap_or(node.rotation),
            sample.scale.unwrap_or(node.scale),
        );
    }
    let node = *model
        .skin
        .joints
        .get(joint)
        .ok_or(RenderError::Missing("joint index"))?;
    // Walk the ancestor chain (bounded by the node count).
    let mut chain = vec![node];
    let mut cursor = model.nodes[node].parent;
    while let Some(parent) = cursor {
        chain.push(parent);
        cursor = model.nodes[parent].parent;
        if chain.len() > model.nodes.len() {
            return Err(RenderError::Document(
                "node hierarchy contains a cycle".to_string(),
            ));
        }
    }
    let mut world = Mat4::IDENTITY;
    for &ancestor in chain.iter().rev() {
        world = world.multiply(locals[ancestor]);
    }
    Ok(world.translation())
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAVE: &[u8] = include_bytes!("../tests/fixtures/glb_anim_wave.glb");
    const WAVE_ALT: &[u8] = include_bytes!("../tests/fixtures/glb_anim_wave_alt.glb");
    const NOANIM: &[u8] = include_bytes!("../tests/fixtures/glb_anim_noanim.glb");

    const TOL: f64 = 1e-6;
    // sin/cos of 22.5 degrees: the 45-degree Z rotation.
    const SIN_22_5: f64 = 0.382_683_432_365_089_8;
    const COS_22_5: f64 = 0.923_879_532_511_286_7;

    fn wave() -> (Model, GlbAnimation) {
        let model = crate::model::load_model(WAVE).expect("fixture loads");
        let animations = load_glb_animations(WAVE).expect("animations decode");
        assert_eq!(animations.len(), 1);
        (model, animations.into_iter().next().expect("one animation"))
    }

    #[test]
    fn mid_span_rotation_matches_hand_computed() {
        let (_model, animation) = wave();
        assert_eq!(animation.name, "wave");
        let samples = animation.sample(0.5);
        let elbow = samples.iter().find(|s| s.node == 1).expect("elbow sampled");
        let rotation = elbow.rotation.expect("rotation driven");
        let expected = [0.0, 0.0, SIN_22_5, COS_22_5];
        for (got, want) in rotation.iter().zip(expected.iter()) {
            assert!(
                (got - want).abs() < TOL,
                "rotation {rotation:?} vs {expected:?}"
            );
        }
        // Quarter span: 22.5 degrees about Z.
        let quarter = animation.sample(0.25);
        let elbow = quarter.iter().find(|s| s.node == 1).expect("elbow sampled");
        let rotation = elbow.rotation.expect("rotation driven");
        let half = 22.5_f64.to_radians() / 2.0;
        assert!((rotation[2] - half.sin()).abs() < TOL);
        assert!((rotation[3] - half.cos()).abs() < TOL);
        // Morph weight at mid span: 0.5 exactly (linear 0 -> 1).
        let mesh = samples.iter().find(|s| s.node == 2).expect("mesh sampled");
        let weights = mesh.weights.as_ref().expect("weights driven");
        assert_eq!(weights.len(), 1);
        assert!((weights[0] - 0.5).abs() < TOL);
    }

    #[test]
    fn joint_matrix_at_mid_span_matches_hand_computed() {
        let (model, animation) = wave();
        let matrices = animated_joint_matrices(&model, &animation, 0.5).expect("matrices");
        assert_eq!(matrices.len(), 2);
        // Root joint: world == its rest translation, inverse
        // bind cancels it — the identity.
        let root_t = matrices[0].translation();
        assert!(root_t.length() < 1e-9, "root joint matrix {root_t:?}");
        // Elbow: translation = (1.5*sin45, 1.5 - 1.5*cos45, 0).
        let elbow_t = matrices[1].translation();
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let expected = V3::new(1.5 * s, 1.5 - 1.5 * s, 0.0);
        assert!(
            elbow_t.minus(expected).length() < TOL,
            "elbow joint translation {elbow_t:?} vs {expected:?}"
        );
    }

    #[test]
    fn no_animation_fixture_stays_at_setup() {
        let animations = load_glb_animations(NOANIM).expect("decodes");
        assert!(
            animations.is_empty(),
            "noanim fixture carries no animations"
        );
        let model = crate::model::load_model(NOANIM).expect("fixture loads");
        let setup = setup_joint_matrices(&model).expect("setup matrices");
        // The wave fixture at t = 0 (identity key) must
        // reproduce the same setup pose.
        let (wave_model, animation) = wave();
        let at_zero = animated_joint_matrices(&wave_model, &animation, 0.0).expect("matrices");
        assert_eq!(setup.len(), at_zero.len());
        for (a, b) in setup.iter().zip(at_zero.iter()) {
            for (x, y) in a.to_f32_cols().iter().zip(b.to_f32_cols().iter()) {
                assert!((x - y).abs() < 1e-6, "setup vs t=0 differ");
            }
        }
    }

    #[test]
    fn altered_channel_changes_the_pose() {
        let (_model, animation) = wave();
        let alt_model = crate::model::load_model(WAVE_ALT).expect("alt loads");
        let alt = load_glb_animations(WAVE_ALT)
            .expect("alt decodes")
            .into_iter()
            .next()
            .expect("one animation");
        let _ = alt_model;
        let base = animation.sample(0.5);
        let changed = alt.sample(0.5);
        let base_q = base
            .iter()
            .find(|s| s.node == 1)
            .and_then(|s| s.rotation)
            .expect("base rotation");
        let alt_q = changed
            .iter()
            .find(|s| s.node == 1)
            .and_then(|s| s.rotation)
            .expect("alt rotation");
        // Alt fixture ends at 45 degrees, so mid span is 22.5.
        assert!((alt_q[2] - (11.25_f64.to_radians()).sin()).abs() < TOL);
        assert!(
            (base_q[2] - alt_q[2]).abs() > 0.1,
            "altered channel must move the pose"
        );
    }

    #[test]
    fn twin_run_is_bit_identical() {
        let (model, animation) = wave();
        let first = animated_joint_matrices(&model, &animation, 0.5).expect("first");
        let (model2, animation2) = wave();
        let second = animated_joint_matrices(&model2, &animation2, 0.5).expect("second");
        for (a, b) in first.iter().zip(second.iter()) {
            assert_eq!(a.to_f32_cols(), b.to_f32_cols());
        }
    }
}
