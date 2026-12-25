//! torogao-crowd: the crowd animation foundation (ZZZ
//! NPCCrowd.Animation, census S4; programme item B4).
//!
//! ZZZ's crowd stack has three paths: a CPU animator with
//! script-defined animation graphs, a clip-texture GPU path,
//! and a montage manager over both. This crate builds the
//! data foundation all three share: a clip-texture baker that
//! samples clips through `torogao-batch-sampler` into a
//! vertical atlas artefact (frames × bone channels, byte-
//! identical across twin bakes), a OneState-class CPU graph
//! sampler (a single-state graph as data over the batch
//! sampler), and the montage data model with its deterministic
//! evaluator.
//!
//! Deferred (programme item, Phase 8/runtime ledgers): the
//! full three-path crowd runtime, the instanced rendering
//! path, and the LookAt-IK job pass.

#![forbid(unsafe_code)]

use std::fmt;

use torogao_batch_sampler::{
    ClipRegistry, Pose, SamplerError, Skeleton, sample_clip,
};

/// Channels per bone in the clip texture (pos3 + quat4 + scale3).
pub const CHANNELS_PER_BONE: usize = 10;
/// Hard bounds.
pub const ATLAS_FRAMES_MAX: usize = 1_000_000;
/// Hard bound on montage segments.
pub const SEGMENTS_MAX: usize = 100_000;

/// Named refusals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CrowdError {
    BadFps,
    BadFrameCount,
    EmptyClipName,
    NonFiniteTime,
    NegativeTime,
    BadSpeed,
    EmptyGraph,
    SegmentOutOfRange,
    TooManySegments,
    AtlasMismatch,
    Sampler(String),
}

impl fmt::Display for CrowdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for CrowdError {}

impl From<SamplerError> for CrowdError {
    fn from(e: SamplerError) -> Self {
        CrowdError::Sampler(e.to_string())
    }
}

pub type CrowdResult<T> = Result<T, CrowdError>;

fn check_time(t: f32) -> CrowdResult<()> {
    if !t.is_finite() {
        return Err(CrowdError::NonFiniteTime);
    }
    if t < 0.0 {
        return Err(CrowdError::NegativeTime);
    }
    Ok(())
}

/// The clip-texture atlas artefact: frames laid out as rows,
/// bone channels as columns (the census's vertical atlas).
#[derive(Debug, Clone, PartialEq)]
pub struct ClipTexture {
    pub clip: String,
    pub fps: u32,
    /// Columns: bones × CHANNELS_PER_BONE.
    pub width: usize,
    /// Rows: one per baked frame.
    pub height: usize,
    /// Row-major texel data.
    pub data: Vec<f32>,
}

impl ClipTexture {
    /// Canonical bytes (header + f32 little-endian bits):
    /// twin bakes compare equal byte for byte.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.data.len() * 4 + 64);
        out.extend_from_slice(b"torogao-clip-texture/1\n");
        out.extend_from_slice(&(self.clip.len() as u32).to_le_bytes());
        out.extend_from_slice(self.clip.as_bytes());
        out.extend_from_slice(&self.fps.to_le_bytes());
        out.extend_from_slice(&(self.width as u32).to_le_bytes());
        out.extend_from_slice(&(self.height as u32).to_le_bytes());
        for v in &self.data {
            out.extend_from_slice(&v.to_bits().to_le_bytes());
        }
        out
    }
    /// Read one bone's pose out of one frame row.
    pub fn bone_pose(&self, frame: usize, bone: usize) -> CrowdResult<[f32; CHANNELS_PER_BONE]> {
        if frame >= self.height || (bone + 1) * CHANNELS_PER_BONE > self.width {
            return Err(CrowdError::SegmentOutOfRange);
        }
        let base = frame * self.width + bone * CHANNELS_PER_BONE;
        let mut out = [0.0f32; CHANNELS_PER_BONE];
        out.copy_from_slice(&self.data[base..base + CHANNELS_PER_BONE]);
        Ok(out)
    }
}

/// Bake a clip into a clip texture: sample `frames` frames at
/// `fps` through the batch sampler, one atlas row per frame.
pub fn bake_clip_texture(
    registry: &ClipRegistry,
    skeleton: &Skeleton,
    clip: &str,
    fps: u32,
    frames: usize,
) -> CrowdResult<ClipTexture> {
    if fps == 0 {
        return Err(CrowdError::BadFps);
    }
    if frames == 0 || frames > ATLAS_FRAMES_MAX {
        return Err(CrowdError::BadFrameCount);
    }
    if clip.is_empty() {
        return Err(CrowdError::EmptyClipName);
    }
    let width = skeleton.bone_count() * CHANNELS_PER_BONE;
    let mut data = Vec::with_capacity(width * frames);
    for f in 0..frames {
        let t = f as f32 / fps as f32;
        let pose = sample_clip(registry, skeleton, clip, t)?;
        push_pose(&mut data, &pose);
    }
    Ok(ClipTexture {
        clip: clip.to_string(),
        fps,
        width,
        height: frames,
        data,
    })
}

fn push_pose(data: &mut Vec<f32>, pose: &Pose) {
    for b in &pose.bones {
        data.extend_from_slice(&b.pos);
        data.extend_from_slice(&b.quat);
        data.extend_from_slice(&b.scale);
    }
}

/// A OneState-class graph: a single state playing one clip,
/// as data (the census's OneState/SimpleOneState shape).
#[derive(Debug, Clone, PartialEq)]
pub struct OneStateGraph {
    pub clip: String,
    pub speed: f32,
    pub looping: bool,
}

impl OneStateGraph {
    pub fn new(clip: String, speed: f32, looping: bool) -> CrowdResult<Self> {
        if clip.is_empty() {
            return Err(CrowdError::EmptyClipName);
        }
        if !speed.is_finite() || speed <= 0.0 {
            return Err(CrowdError::BadSpeed);
        }
        Ok(Self {
            clip,
            speed,
            looping,
        })
    }
    /// The graph sampler: advance an agent's local time and
    /// sample the state's clip through the batch sampler.
    pub fn sample(
        &self,
        registry: &ClipRegistry,
        skeleton: &Skeleton,
        agent_time: f32,
    ) -> CrowdResult<Pose> {
        check_time(agent_time)?;
        let clip = registry.get(&self.clip)?;
        let mut t = agent_time * self.speed;
        if self.looping && clip.duration > 0.0 {
            t %= clip.duration;
        }
        Ok(sample_clip(registry, skeleton, &self.clip, t)?)
    }
}

/// One montage segment: a prioritised clip segment applying
/// to a range of agents over a time window.
#[derive(Debug, Clone, PartialEq)]
pub struct MontageSegment {
    pub clip: String,
    pub priority: i32,
    pub start: f32,
    pub duration: f32,
    pub agent_first: u32,
    pub agent_last: u32, // inclusive
}

/// The montage data model: prioritised clip segments over
/// agents, as data.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Montage {
    pub segments: Vec<MontageSegment>,
}

impl Montage {
    pub fn new(segments: Vec<MontageSegment>) -> CrowdResult<Self> {
        if segments.len() > SEGMENTS_MAX {
            return Err(CrowdError::TooManySegments);
        }
        for s in &segments {
            if s.clip.is_empty() {
                return Err(CrowdError::EmptyClipName);
            }
            check_time(s.start)?;
            if !s.duration.is_finite() || s.duration <= 0.0 {
                return Err(CrowdError::BadFrameCount);
            }
            if s.agent_last < s.agent_first {
                return Err(CrowdError::SegmentOutOfRange);
            }
        }
        Ok(Self { segments })
    }

    /// The deterministic evaluator: for (agent, time), the
    /// winning segment is the active one with the highest
    /// priority; ties break to the lowest segment index.
    /// Returns the clip and its segment-local time.
    pub fn evaluate(&self, agent: u32, time: f32) -> CrowdResult<Option<(String, f32)>> {
        check_time(time)?;
        let mut best: Option<(i32, usize, &MontageSegment)> = None;
        for (i, s) in self.segments.iter().enumerate() {
            if agent < s.agent_first || agent > s.agent_last {
                continue;
            }
            if time < s.start || time >= s.start + s.duration {
                continue;
            }
            match best {
                Some((p, _, _)) if p >= s.priority => {}
                _ => best = Some((s.priority, i, s)),
            }
        }
        Ok(best.map(|(_, _, s)| (s.clip.clone(), time - s.start)))
    }

    /// Evaluate and sample the winning segment's clip.
    pub fn sample(
        &self,
        registry: &ClipRegistry,
        skeleton: &Skeleton,
        agent: u32,
        time: f32,
    ) -> CrowdResult<Option<Pose>> {
        match self.evaluate(agent, time)? {
            None => Ok(None),
            Some((clip, local)) => Ok(Some(sample_clip(registry, skeleton, &clip, local)?)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use torogao_batch_sampler::{Clip, Component, Curve, CurveId, Key};

    fn fixture() -> (ClipRegistry, Skeleton) {
        let sk = Skeleton::new(vec!["root".into(), "arm".into()], vec![-1, 0]).unwrap();
        let mut r = ClipRegistry::new();
        for (name, v) in [("walk", 2.0f32), ("wave", 5.0f32)] {
            r.register(
                Clip::new(
                    name.into(),
                    1.0,
                    vec![
                        Curve::new(
                            CurveId(1),
                            1,
                            Component::PosX,
                            vec![Key { time: 0.0, value: v }, Key { time: 1.0, value: v }],
                        )
                        .unwrap(),
                    ],
                )
                .unwrap(),
            )
            .unwrap();
        }
        (r, sk)
    }

    // --- validation half ---
    #[test]
    fn clip_texture_bake_layout_and_twin_identity() {
        let (r, sk) = fixture();
        let a = bake_clip_texture(&r, &sk, "walk", 10, 5).unwrap();
        let b = bake_clip_texture(&r, &sk, "walk", 10, 5).unwrap();
        assert_eq!(a.to_bytes(), b.to_bytes());
        assert_eq!(a.width, 20);
        assert_eq!(a.height, 5);
        assert_eq!(a.bone_pose(0, 1).unwrap()[0], 2.0);
    }
    #[test]
    fn one_state_graph_samples_and_loops() {
        let (r, sk) = fixture();
        let g = OneStateGraph::new("walk".into(), 1.0, true).unwrap();
        let p = g.sample(&r, &sk, 2.5).unwrap(); // loops to 0.5
        assert_eq!(p.bones[1].pos[0], 2.0);
        let g2 = OneStateGraph::new("walk".into(), 2.0, false).unwrap();
        let p2 = g2.sample(&r, &sk, 0.25).unwrap();
        assert_eq!(p2.bones[1].pos[0], 2.0);
    }
    #[test]
    fn montage_priority_and_agent_ranges() {
        let (r, sk) = fixture();
        let m = Montage::new(vec![
            MontageSegment { clip: "walk".into(), priority: 1, start: 0.0, duration: 10.0, agent_first: 0, agent_last: 99 },
            MontageSegment { clip: "wave".into(), priority: 5, start: 2.0, duration: 2.0, agent_first: 10, agent_last: 20 },
        ])
        .unwrap();
        assert_eq!(m.evaluate(15, 3.0).unwrap(), Some(("wave".into(), 1.0)));
        assert_eq!(m.evaluate(50, 3.0).unwrap(), Some(("walk".into(), 3.0)));
        assert_eq!(m.evaluate(15, 9.0).unwrap(), Some(("walk".into(), 9.0)));
        let p = m.sample(&r, &sk, 15, 3.0).unwrap().unwrap();
        assert_eq!(p.bones[1].pos[0], 5.0);
    }
    #[test]
    fn montage_tie_breaks_to_lowest_index() {
        let m = Montage::new(vec![
            MontageSegment { clip: "walk".into(), priority: 3, start: 0.0, duration: 5.0, agent_first: 0, agent_last: 9 },
            MontageSegment { clip: "wave".into(), priority: 3, start: 0.0, duration: 5.0, agent_first: 0, agent_last: 9 },
        ])
        .unwrap();
        assert_eq!(m.evaluate(0, 1.0).unwrap().unwrap().0, "walk");
    }

    // --- adversarial half ---
    #[test]
    fn bad_bake_params_are_refused() {
        let (r, sk) = fixture();
        assert_eq!(bake_clip_texture(&r, &sk, "walk", 0, 5), Err(CrowdError::BadFps));
        assert_eq!(bake_clip_texture(&r, &sk, "walk", 10, 0), Err(CrowdError::BadFrameCount));
        assert_eq!(bake_clip_texture(&r, &sk, "", 10, 5), Err(CrowdError::EmptyClipName));
        assert!(matches!(
            bake_clip_texture(&r, &sk, "nope", 10, 5),
            Err(CrowdError::Sampler(_))
        ));
    }
    #[test]
    fn bad_graph_and_segment_inputs_are_refused() {
        assert_eq!(OneStateGraph::new("".into(), 1.0, true), Err(CrowdError::EmptyClipName));
        assert_eq!(OneStateGraph::new("x".into(), 0.0, true), Err(CrowdError::BadSpeed));
        assert_eq!(OneStateGraph::new("x".into(), f32::NAN, true), Err(CrowdError::BadSpeed));
        assert_eq!(
            Montage::new(vec![MontageSegment { clip: "x".into(), priority: 0, start: 0.0, duration: 1.0, agent_first: 5, agent_last: 2 }]),
            Err(CrowdError::SegmentOutOfRange)
        );
        assert_eq!(
            Montage::new(vec![MontageSegment { clip: "x".into(), priority: 0, start: -1.0, duration: 1.0, agent_first: 0, agent_last: 2 }]),
            Err(CrowdError::NegativeTime)
        );
    }
    #[test]
    fn out_of_range_reads_and_times_are_refused() {
        let (r, sk) = fixture();
        let tex = bake_clip_texture(&r, &sk, "walk", 10, 2).unwrap();
        assert_eq!(tex.bone_pose(5, 0), Err(CrowdError::SegmentOutOfRange));
        assert_eq!(tex.bone_pose(0, 9), Err(CrowdError::SegmentOutOfRange));
        let g = OneStateGraph::new("walk".into(), 1.0, true).unwrap();
        assert_eq!(g.sample(&r, &sk, -1.0), Err(CrowdError::NegativeTime));
        assert_eq!(g.sample(&r, &sk, f32::INFINITY), Err(CrowdError::NonFiniteTime));
    }
}
