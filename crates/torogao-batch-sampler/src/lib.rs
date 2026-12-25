//! torogao-batch-sampler: the data-oriented animation path
//! (ZZZ NapAnimator + Animage, census S2/S3; programme item B1).
//!
//! Clips are registered by name. Bones are flat index/parent
//! arrays. Curves are addressed by generic curve IDs and target
//! one (bone, component) lane. The batch sampler takes a set of
//! (clip, weight, time) requests and produces one posed bone
//! array — the blend-ready core the Phase 1 blending layer
//! presupposes. Sampling is a pure function: same inputs, same
//! pose, byte for byte (see [`Pose::to_bytes`]).
//!
//! The Animage-shaped component contract ([`AnimageComponent`])
//! is typed control parameters in, last-frame bone state in,
//! posed bones out.
//!
//! Deferred (programme item, Phase 1/4 ledgers): Animage graph
//! semantics — the graph layer above this sampler is
//! field-resident in the census evidence and is not built here.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt;

/// Hard bounds (Tiger Style: every surface is bounded).
pub const BONES_MAX: usize = 4_096;
/// Hard bound on registered clips.
pub const CLIPS_MAX: usize = 4_096;
/// Hard bound on curves per clip.
pub const CURVES_PER_CLIP_MAX: usize = 65_536;
/// Hard bound on keys per curve.
pub const KEYS_PER_CURVE_MAX: usize = 100_000;
/// Hard bound on clips blended in one batch request.
pub const BATCH_CLIPS_MAX: usize = 256;

/// Named refusals. Every fallible operation fails with one of
/// these; nothing panics on bad input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SamplerError {
    EmptyName,
    DuplicateClip(String),
    UnknownClip(String),
    TooManyClips,
    TooManyBones,
    SkeletonLengthMismatch,
    /// Parent index must be -1 (root) or strictly less than the
    /// bone's own index (flat topological order).
    BadParent { bone: usize, parent: i32 },
    BoneOutOfRange { bone: u32 },
    CurveEmpty { curve: u32 },
    CurveKeysUnsorted { curve: u32 },
    CurveNonFinite { curve: u32 },
    BadDuration,
    NegativeWeight,
    NonFiniteWeight,
    NonFiniteTime,
    ZeroTotalWeight,
    EmptyBatch,
    BatchTooLarge,
    MissingParam(&'static str),
    ParamTypeMismatch(&'static str),
}

impl fmt::Display for SamplerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for SamplerError {}

pub type SamplerResult<T> = Result<T, SamplerError>;

/// A skeleton as flat arrays: `parents[i]` is the parent bone
/// index of bone `i`, or -1 for a root. Parents must precede
/// children (topological order), matching the census's flat
/// index/parent layout.
#[derive(Debug, Clone, PartialEq)]
pub struct Skeleton {
    pub names: Vec<String>,
    pub parents: Vec<i32>,
}

impl Skeleton {
    pub fn new(names: Vec<String>, parents: Vec<i32>) -> SamplerResult<Self> {
        if names.len() != parents.len() {
            return Err(SamplerError::SkeletonLengthMismatch);
        }
        if names.len() > BONES_MAX {
            return Err(SamplerError::TooManyBones);
        }
        for (i, &p) in parents.iter().enumerate() {
            if p < -1 || p as i64 >= i as i64 {
                return Err(SamplerError::BadParent { bone: i, parent: p });
            }
        }
        Ok(Self { names, parents })
    }
    pub fn bone_count(&self) -> usize {
        self.names.len()
    }
}

/// Generic curve identifier (the census's generic curve IDs:
/// curves are addressed by ID, not by property path strings).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CurveId(pub u32);

/// One scalar lane of a bone's local transform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Component {
    PosX,
    PosY,
    PosZ,
    QuatX,
    QuatY,
    QuatZ,
    QuatW,
    ScaleX,
    ScaleY,
    ScaleZ,
}

impl Component {
    /// Lane index inside the 10-lane bone layout.
    pub fn lane(self) -> usize {
        self as usize
    }
    /// The identity-pose value of this lane.
    pub fn identity(self) -> f32 {
        match self {
            Component::QuatW | Component::ScaleX | Component::ScaleY | Component::ScaleZ => 1.0,
            _ => 0.0,
        }
    }
}

/// One keyframe on a curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Key {
    pub time: f32,
    pub value: f32,
}

/// A scalar curve: keys sorted by time, linearly interpolated,
/// clamped to the end keys outside the keyed range.
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    pub id: CurveId,
    pub bone: u32,
    pub component: Component,
    pub keys: Vec<Key>,
}

impl Curve {
    pub fn new(
        id: CurveId,
        bone: u32,
        component: Component,
        keys: Vec<Key>,
    ) -> SamplerResult<Self> {
        if keys.is_empty() {
            return Err(SamplerError::CurveEmpty { curve: id.0 });
        }
        if keys.len() > KEYS_PER_CURVE_MAX {
            return Err(SamplerError::CurveEmpty { curve: id.0 });
        }
        for k in &keys {
            if !k.time.is_finite() || !k.value.is_finite() {
                return Err(SamplerError::CurveNonFinite { curve: id.0 });
            }
        }
        for w in keys.windows(2) {
            if w[1].time < w[0].time {
                return Err(SamplerError::CurveKeysUnsorted { curve: id.0 });
            }
        }
        Ok(Self {
            id,
            bone,
            component,
            keys,
        })
    }

    /// Sample at `time` (clamped to the keyed range).
    pub fn sample(&self, time: f32) -> f32 {
        let keys = &self.keys;
        if time <= keys[0].time {
            return keys[0].value;
        }
        let last = keys[keys.len() - 1];
        if time >= last.time {
            return last.value;
        }
        // Binary search for the segment containing `time`.
        let mut lo = 0usize;
        let mut hi = keys.len() - 1;
        while hi - lo > 1 {
            let mid = (lo + hi) / 2;
            if keys[mid].time <= time {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let (a, b) = (keys[lo], keys[hi]);
        let span = b.time - a.time;
        if span <= 0.0 {
            return b.value;
        }
        let t = (time - a.time) / span;
        a.value + (b.value - a.value) * t
    }
}

/// A named clip: a duration plus its curves.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    pub name: String,
    pub duration: f32,
    pub curves: Vec<Curve>,
}

impl Clip {
    pub fn new(name: String, duration: f32, curves: Vec<Curve>) -> SamplerResult<Self> {
        if name.is_empty() {
            return Err(SamplerError::EmptyName);
        }
        if !duration.is_finite() || duration < 0.0 {
            return Err(SamplerError::BadDuration);
        }
        if curves.len() > CURVES_PER_CLIP_MAX {
            return Err(SamplerError::CurveEmpty { curve: 0 });
        }
        Ok(Self {
            name,
            duration,
            curves,
        })
    }
}

/// The clip registry: clips addressed by name.
#[derive(Debug, Clone, Default)]
pub struct ClipRegistry {
    clips: BTreeMap<String, Clip>,
}

impl ClipRegistry {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn register(&mut self, clip: Clip) -> SamplerResult<()> {
        if self.clips.len() >= CLIPS_MAX {
            return Err(SamplerError::TooManyClips);
        }
        if self.clips.contains_key(&clip.name) {
            return Err(SamplerError::DuplicateClip(clip.name.clone()));
        }
        self.clips.insert(clip.name.clone(), clip);
        Ok(())
    }
    pub fn get(&self, name: &str) -> SamplerResult<&Clip> {
        self.clips
            .get(name)
            .ok_or_else(|| SamplerError::UnknownClip(name.to_string()))
    }
    pub fn len(&self) -> usize {
        self.clips.len()
    }
    pub fn is_empty(&self) -> bool {
        self.clips.is_empty()
    }
}

/// One bone's local pose: the 10-lane layout the curves write.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BonePose {
    pub pos: [f32; 3],
    pub quat: [f32; 4],
    pub scale: [f32; 3],
}

impl BonePose {
    pub const IDENTITY: BonePose = BonePose {
        pos: [0.0; 3],
        quat: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
    };
    fn lane_mut(&mut self, c: Component) -> &mut f32 {
        match c {
            Component::PosX => &mut self.pos[0],
            Component::PosY => &mut self.pos[1],
            Component::PosZ => &mut self.pos[2],
            Component::QuatX => &mut self.quat[0],
            Component::QuatY => &mut self.quat[1],
            Component::QuatZ => &mut self.quat[2],
            Component::QuatW => &mut self.quat[3],
            Component::ScaleX => &mut self.scale[0],
            Component::ScaleY => &mut self.scale[1],
            Component::ScaleZ => &mut self.scale[2],
        }
    }
    fn lane(&self, c: Component) -> f32 {
        match c {
            Component::PosX => self.pos[0],
            Component::PosY => self.pos[1],
            Component::PosZ => self.pos[2],
            Component::QuatX => self.quat[0],
            Component::QuatY => self.quat[1],
            Component::QuatZ => self.quat[2],
            Component::QuatW => self.quat[3],
            Component::ScaleX => self.scale[0],
            Component::ScaleY => self.scale[1],
            Component::ScaleZ => self.scale[2],
        }
    }
}

/// A posed bone array — the sampler's output artefact.
#[derive(Debug, Clone, PartialEq)]
pub struct Pose {
    pub bones: Vec<BonePose>,
}

impl Pose {
    pub fn identity(bone_count: usize) -> Self {
        Self {
            bones: vec![BonePose::IDENTITY; bone_count],
        }
    }
    /// Canonical byte encoding (little-endian bit patterns, in
    /// bone order): the determinism gate compares these bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.bones.len() * 40);
        for b in &self.bones {
            for v in b.pos.iter().chain(b.quat.iter()).chain(b.scale.iter()) {
                out.extend_from_slice(&v.to_bits().to_le_bytes());
            }
        }
        out
    }
}

/// One entry of a batch request.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipWeight {
    pub clip: String,
    pub weight: f32,
    pub time: f32,
}

/// Sample one clip at `time` into a fresh pose over `skeleton`.
pub fn sample_clip(
    registry: &ClipRegistry,
    skeleton: &Skeleton,
    clip_name: &str,
    time: f32,
) -> SamplerResult<Pose> {
    if !time.is_finite() {
        return Err(SamplerError::NonFiniteTime);
    }
    let clip = registry.get(clip_name)?;
    let t = time.clamp(0.0, clip.duration);
    let mut pose = Pose::identity(skeleton.bone_count());
    for curve in &clip.curves {
        let bone = curve.bone as usize;
        if bone >= skeleton.bone_count() {
            return Err(SamplerError::BoneOutOfRange { bone: curve.bone });
        }
        *pose.bones[bone].lane_mut(curve.component) = curve.sample(t);
    }
    Ok(pose)
}

/// The batch sampling operation: weighted multi-clip sampling.
///
/// Blend law (named, deterministic): per lane, the weighted
/// mean of the per-clip lane values with the identity lane
/// value filling the weight shortfall below 1.0; quaternion
/// lanes are sign-aligned to the first contributing clip's
/// quaternion, summed, then normalised (a zero sum falls back
/// to identity). Weights above a 1.0 total are normalised by
/// the total. Requests are applied in slice order — order is
/// part of the input, so the result is a pure function of it.
pub fn sample_batch(
    registry: &ClipRegistry,
    skeleton: &Skeleton,
    batch: &[ClipWeight],
) -> SamplerResult<Pose> {
    if batch.is_empty() {
        return Err(SamplerError::EmptyBatch);
    }
    if batch.len() > BATCH_CLIPS_MAX {
        return Err(SamplerError::BatchTooLarge);
    }
    let mut total = 0.0f32;
    for cw in batch {
        if !cw.weight.is_finite() {
            return Err(SamplerError::NonFiniteWeight);
        }
        if cw.weight < 0.0 {
            return Err(SamplerError::NegativeWeight);
        }
        total += cw.weight;
    }
    if total <= 0.0 {
        return Err(SamplerError::ZeroTotalWeight);
    }
    let norm = if total > 1.0 { total } else { 1.0 };
    let fill = (1.0 - total.min(1.0)) / norm;

    let n = skeleton.bone_count();
    // Accumulate weighted lane sums; quats handled per bone after.
    let mut acc = vec![[0.0f32; 10]; n];
    let mut quat_ref: Vec<Option<[f32; 4]>> = vec![None; n];
    for cw in batch {
        let pose = sample_clip(registry, skeleton, &cw.clip, cw.time)?;
        let w = cw.weight / norm;
        for (i, bone) in pose.bones.iter().enumerate() {
            if quat_ref[i].is_none() && cw.weight > 0.0 {
                quat_ref[i] = Some(bone.quat);
            }
            let sign = match quat_ref[i] {
                Some(r) => {
                    let d = r[0] * bone.quat[0]
                        + r[1] * bone.quat[1]
                        + r[2] * bone.quat[2]
                        + r[3] * bone.quat[3];
                    if d < 0.0 {
                        -1.0
                    } else {
                        1.0
                    }
                }
                None => 1.0,
            };
            for c in [
                Component::PosX,
                Component::PosY,
                Component::PosZ,
                Component::ScaleX,
                Component::ScaleY,
                Component::ScaleZ,
            ] {
                acc[i][c.lane()] += bone.lane(c) * w;
            }
            for (j, c) in [
                Component::QuatX,
                Component::QuatY,
                Component::QuatZ,
                Component::QuatW,
            ]
            .iter()
            .enumerate()
            {
                acc[i][c.lane()] += bone.quat[j] * sign * w;
            }
        }
    }
    let mut out = Pose::identity(n);
    for i in 0..n {
        for c in [
            Component::PosX,
            Component::PosY,
            Component::PosZ,
            Component::ScaleX,
            Component::ScaleY,
            Component::ScaleZ,
        ] {
            *out.bones[i].lane_mut(c) = acc[i][c.lane()] + c.identity() * fill;
        }
        let q = [
            acc[i][3] + 0.0 * fill,
            acc[i][4],
            acc[i][5],
            acc[i][6] + 1.0 * fill,
        ];
        let len = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
        out.bones[i].quat = if len > 1e-12 {
            [q[0] / len, q[1] / len, q[2] / len, q[3] / len]
        } else {
            [0.0, 0.0, 0.0, 1.0]
        };
    }
    Ok(out)
}

/// Animage typed control parameter (census S3 contract).
#[derive(Debug, Clone, PartialEq)]
pub enum ControlParam {
    Float(f32),
    Int(i32),
    Vec2([f32; 2]),
    Vec3([f32; 3]),
    Vec4([f32; 4]),
    PosQuat { pos: [f32; 3], quat: [f32; 4] },
    PosQuatWithScale { pos: [f32; 3], quat: [f32; 4], scale: [f32; 3] },
}

/// The Animage-shaped component: typed control params in,
/// last-frame bone state in, posed bones out.
///
/// Contract: the `time` Float param is the sample time; one
/// Float param named `weight.<clip>` per contributing clip
/// gives its batch weight; the batch result is blended over
/// the last-frame pose by the weight shortfall (the batch
/// sampler's fill law already accounts for it against
/// identity — here the fill base is the last frame instead).
#[derive(Debug, Clone, Default)]
pub struct AnimageComponent {
    pub params: BTreeMap<String, ControlParam>,
}

impl AnimageComponent {
    pub fn set(&mut self, name: &str, param: ControlParam) {
        self.params.insert(name.to_string(), param);
    }
    fn float_param(&self, name: &'static str) -> SamplerResult<Option<f32>> {
        match self.params.get(name) {
            None => Ok(None),
            Some(ControlParam::Float(v)) => Ok(Some(*v)),
            Some(_) => Err(SamplerError::ParamTypeMismatch(name)),
        }
    }
    /// Evaluate: params + last frame -> posed bones.
    pub fn evaluate(
        &self,
        registry: &ClipRegistry,
        skeleton: &Skeleton,
        last_frame: &Pose,
    ) -> SamplerResult<Pose> {
        if last_frame.bones.len() != skeleton.bone_count() {
            return Err(SamplerError::SkeletonLengthMismatch);
        }
        let time = self
            .float_param("time")?
            .ok_or(SamplerError::MissingParam("time"))?;
        let mut batch = Vec::new();
        for (name, param) in &self.params {
            if let Some(clip) = name.strip_prefix("weight.") {
                match param {
                    ControlParam::Float(w) => batch.push(ClipWeight {
                        clip: clip.to_string(),
                        weight: *w,
                        time,
                    }),
                    _ => return Err(SamplerError::ParamTypeMismatch("weight.<clip>")),
                }
            }
        }
        if batch.is_empty() {
            // No clip weights: the component passes the last
            // frame through unchanged (named behaviour).
            return Ok(last_frame.clone());
        }
        // Sample against identity fill, then re-fill the
        // shortfall from the last frame.
        let total: f32 = batch.iter().map(|c| c.weight.max(0.0)).sum();
        let sampled = sample_batch(registry, skeleton, &batch)?;
        if total >= 1.0 {
            return Ok(sampled);
        }
        let rest = 1.0 - total;
        let mut out = sampled;
        for i in 0..skeleton.bone_count() {
            for c in [
                Component::PosX,
                Component::PosY,
                Component::PosZ,
                Component::ScaleX,
                Component::ScaleY,
                Component::ScaleZ,
            ] {
                let cur = out.bones[i].lane(c);
                *out.bones[i].lane_mut(c) = cur - c.identity() * rest + last_frame.bones[i].lane(c) * rest;
            }
            // Quats: the batch fill already normalised against
            // identity; re-blending quats against an arbitrary
            // last frame is the graph layer's job (deferred) —
            // the foundation keeps the sampled quaternion.
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skeleton() -> Skeleton {
        Skeleton::new(
            vec!["root".into(), "arm".into()],
            vec![-1, 0],
        )
        .unwrap()
    }
    fn clip_a() -> Clip {
        Clip::new(
            "a".into(),
            1.0,
            vec![
                Curve::new(
                    CurveId(1),
                    1,
                    Component::PosX,
                    vec![Key { time: 0.0, value: 0.0 }, Key { time: 1.0, value: 2.0 }],
                )
                .unwrap(),
            ],
        )
        .unwrap()
    }
    fn clip_b() -> Clip {
        Clip::new(
            "b".into(),
            1.0,
            vec![
                Curve::new(
                    CurveId(2),
                    1,
                    Component::PosX,
                    vec![Key { time: 0.0, value: 4.0 }, Key { time: 1.0, value: 4.0 }],
                )
                .unwrap(),
            ],
        )
        .unwrap()
    }
    fn registry() -> ClipRegistry {
        let mut r = ClipRegistry::new();
        r.register(clip_a()).unwrap();
        r.register(clip_b()).unwrap();
        r
    }

    // --- validation half ---
    #[test]
    fn single_clip_sampling_interpolates() {
        let p = sample_clip(&registry(), &skeleton(), "a", 0.5).unwrap();
        assert_eq!(p.bones[1].pos[0], 1.0);
        assert_eq!(p.bones[0], BonePose::IDENTITY);
    }
    #[test]
    fn batch_blend_is_weighted_mean() {
        let p = sample_batch(
            &registry(),
            &skeleton(),
            &[
                ClipWeight { clip: "a".into(), weight: 0.5, time: 1.0 },
                ClipWeight { clip: "b".into(), weight: 0.5, time: 0.0 },
            ],
        )
        .unwrap();
        assert_eq!(p.bones[1].pos[0], 3.0); // (2 + 4) / 2
    }
    #[test]
    fn weight_shortfall_fills_from_identity() {
        let p = sample_batch(
            &registry(),
            &skeleton(),
            &[ClipWeight { clip: "b".into(), weight: 0.25, time: 0.0 }],
        )
        .unwrap();
        assert_eq!(p.bones[1].pos[0], 1.0); // 4*0.25 + 0*0.75
        assert_eq!(p.bones[1].scale, [1.0; 3]);
    }
    #[test]
    fn sampler_output_is_byte_deterministic() {
        let batch = [ClipWeight { clip: "a".into(), weight: 0.7, time: 0.3 }];
        let p1 = sample_batch(&registry(), &skeleton(), &batch).unwrap();
        let p2 = sample_batch(&registry(), &skeleton(), &batch).unwrap();
        assert_eq!(p1.to_bytes(), p2.to_bytes());
    }
    #[test]
    fn animage_component_contract() {
        let mut comp = AnimageComponent::default();
        comp.set("time", ControlParam::Float(1.0));
        comp.set("weight.a", ControlParam::Float(1.0));
        comp.set("speed", ControlParam::Int(2));
        comp.set("offset", ControlParam::Vec3([0.0; 3]));
        comp.set("pose", ControlParam::PosQuatWithScale {
            pos: [0.0; 3],
            quat: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
        });
        let last = Pose::identity(2);
        let out = comp.evaluate(&registry(), &skeleton(), &last).unwrap();
        assert_eq!(out.bones[1].pos[0], 2.0);
    }
    #[test]
    fn animage_no_weights_passes_last_frame_through() {
        let mut comp = AnimageComponent::default();
        comp.set("time", ControlParam::Float(0.0));
        let mut last = Pose::identity(2);
        last.bones[1].pos[0] = 9.0;
        let out = comp.evaluate(&registry(), &skeleton(), &last).unwrap();
        assert_eq!(out.bones[1].pos[0], 9.0);
    }

    // --- adversarial half ---
    #[test]
    fn unknown_clip_is_refused() {
        assert_eq!(
            sample_clip(&registry(), &skeleton(), "nope", 0.0),
            Err(SamplerError::UnknownClip("nope".into()))
        );
    }
    #[test]
    fn duplicate_registration_is_refused() {
        let mut r = registry();
        assert_eq!(
            r.register(clip_a()),
            Err(SamplerError::DuplicateClip("a".into()))
        );
    }
    #[test]
    fn negative_and_nan_weights_are_refused() {
        let sk = skeleton();
        let r = registry();
        assert_eq!(
            sample_batch(&r, &sk, &[ClipWeight { clip: "a".into(), weight: -0.5, time: 0.0 }]),
            Err(SamplerError::NegativeWeight)
        );
        assert_eq!(
            sample_batch(&r, &sk, &[ClipWeight { clip: "a".into(), weight: f32::NAN, time: 0.0 }]),
            Err(SamplerError::NonFiniteWeight)
        );
        assert_eq!(
            sample_batch(&r, &sk, &[ClipWeight { clip: "a".into(), weight: 0.0, time: 0.0 }]),
            Err(SamplerError::ZeroTotalWeight)
        );
        assert_eq!(sample_batch(&r, &sk, &[]), Err(SamplerError::EmptyBatch));
    }
    #[test]
    fn bad_skeleton_and_curve_inputs_are_refused() {
        assert_eq!(
            Skeleton::new(vec!["a".into(), "b".into()], vec![-1, 1]),
            Err(SamplerError::BadParent { bone: 1, parent: 1 })
        );
        assert_eq!(
            Curve::new(CurveId(9), 0, Component::PosX, vec![]),
            Err(SamplerError::CurveEmpty { curve: 9 })
        );
        assert_eq!(
            Curve::new(
                CurveId(9),
                0,
                Component::PosX,
                vec![Key { time: 1.0, value: 0.0 }, Key { time: 0.0, value: 0.0 }]
            ),
            Err(SamplerError::CurveKeysUnsorted { curve: 9 })
        );
        assert_eq!(
            Curve::new(
                CurveId(9),
                0,
                Component::PosX,
                vec![Key { time: 0.0, value: f32::INFINITY }]
            ),
            Err(SamplerError::CurveNonFinite { curve: 9 })
        );
    }
    #[test]
    fn bone_out_of_range_is_refused() {
        let mut r = ClipRegistry::new();
        r.register(
            Clip::new(
                "x".into(),
                1.0,
                vec![Curve::new(CurveId(1), 7, Component::PosY, vec![Key { time: 0.0, value: 1.0 }]).unwrap()],
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            sample_clip(&r, &skeleton(), "x", 0.0),
            Err(SamplerError::BoneOutOfRange { bone: 7 })
        );
    }
    #[test]
    fn animage_param_type_mismatch_is_refused() {
        let mut comp = AnimageComponent::default();
        comp.set("time", ControlParam::Int(3));
        assert_eq!(
            comp.evaluate(&registry(), &skeleton(), &Pose::identity(2)),
            Err(SamplerError::ParamTypeMismatch("time"))
        );
        let mut comp2 = AnimageComponent::default();
        assert_eq!(
            comp2.evaluate(&registry(), &skeleton(), &Pose::identity(2)),
            Err(SamplerError::MissingParam("time"))
        );
    }
}
