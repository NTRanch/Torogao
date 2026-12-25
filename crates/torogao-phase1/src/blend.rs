//! The deterministic blending compiler (DESIGN §6
//! Phase 1, D-1397): clip blending with weight curves,
//! additive layers, transition windows, and an
//! NLA-style track model as *data*, compiled to a
//! frozen blended spec. Compilation is a pure function
//! of the spec — the same spec compiles to the same
//! frozen bytes on every run — and the IK constraints
//! a spec declares are solved by the compiler and
//! frozen into the output, not authored per clip.
//!
//! All spec math is integer: times in µs, values and
//! weights in milli-units. Sampling is at a fixed
//! 10 ms step.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ik::{ChainConstraint, TwoBoneConstraint, TwoBoneSolution, solve_chain, solve_two_bone};
use crate::{canonical_json, sha256_hex};

/// The fixed sampling step of a frozen blend.
pub const SAMPLE_US: i64 = 10_000;

/// The named continuity bound: no channel may step by
/// more than this many milli-units between consecutive
/// samples of the frozen output (the transition-pop
/// metric of the Phase 1 gate).
pub const CONTINUITY_MAX_STEP_MILLI: i64 = 500;

/// The bounded compile horizon (10 minutes).
pub const MAX_DURATION_US: i64 = 600_000_000;

pub const BLEND_FORMAT: &str = "torogao-blend-spec/1";

/// One keyframe: a time and a milli-unit value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    pub t_us: i64,
    pub v_milli: i64,
}

/// Sample a key curve at `t_us`: clamped outside the
/// authored range, linear between keys, in integer
/// math (truncation toward zero — deterministic).
pub fn sample_curve(curve: &[Key], t_us: i64) -> i64 {
    if curve.is_empty() {
        return 0;
    }
    let first = curve[0];
    let last = curve[curve.len() - 1];
    if t_us <= first.t_us {
        return first.v_milli;
    }
    if t_us >= last.t_us {
        return last.v_milli;
    }
    for pair in curve.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if t_us >= a.t_us && t_us <= b.t_us {
            let num = i128::from(b.v_milli - a.v_milli) * i128::from(t_us - a.t_us);
            let den = i128::from(b.t_us - a.t_us);
            return a.v_milli + (num / den) as i64;
        }
    }
    last.v_milli
}

/// A named clip: per-channel keyframe tracks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub name: String,
    pub channels: BTreeMap<String, Vec<Key>>,
}

/// How a track's contribution combines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BlendMode {
    Normal,
    Additive,
}

/// A transition window at a track's head: over
/// `window_us` of track-local time, the track's weight
/// is scaled by this curve (milli-units, 0..=1000).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transition {
    pub window_us: i64,
    pub curve: Vec<Key>,
}

/// One NLA track: a clip placed at `start_us`, with a
/// weight curve, a blend mode, and an optional
/// transition window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub clip: String,
    pub start_us: i64,
    pub weight: Vec<Key>,
    pub mode: BlendMode,
    pub transition: Option<Transition>,
}

/// An IK constraint a blend spec declares for the
/// compiler to solve and freeze.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum IkConstraint {
    TwoBone {
        name: String,
        constraint: TwoBoneConstraint,
    },
    Chain {
        name: String,
        constraint: ChainConstraint,
    },
}

/// A standalone IK solve request (the `ik.solve`
/// capability's input document).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum IkRequest {
    TwoBone { constraint: TwoBoneConstraint },
    Chain { constraint: ChainConstraint },
}

/// A solved, frozen IK result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum FrozenIk {
    TwoBone {
        name: String,
        solution: TwoBoneSolution,
    },
    Chain {
        name: String,
        positions: Vec<[f64; 3]>,
    },
}

/// A `torogao-blend-spec/1` document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlendSpec {
    pub format: String,
    pub duration_us: i64,
    pub clips: Vec<Clip>,
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub ik: Vec<IkConstraint>,
}

/// The frozen output of a compile: sampled channels,
/// frozen IK solutions, and the measured boundary
/// continuity of the frozen samples.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrozenBlend {
    pub format: String,
    pub duration_us: i64,
    pub sample_us: i64,
    pub channels: BTreeMap<String, Vec<i64>>,
    pub ik: Vec<FrozenIk>,
    pub boundary_max_step_milli: i64,
}

impl FrozenBlend {
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let value = serde_json::to_value(self).unwrap_or(serde_json::Value::Null);
        canonical_json(&value)
    }

    pub fn hash(&self) -> String {
        sha256_hex(&self.canonical_bytes())
    }
}

/// A blending refusal by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlendRefusal {
    pub kind: &'static str,
    pub message: String,
}

impl BlendRefusal {
    fn new(kind: &'static str, message: String) -> Self {
        BlendRefusal { kind, message }
    }
}

impl std::fmt::Display for BlendRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "REFUSED {}: {}", self.kind, self.message)
    }
}

impl std::error::Error for BlendRefusal {}

fn check_curve(curve: &[Key], what: &str, limit_us: i64) -> Result<(), BlendRefusal> {
    if curve.is_empty() {
        return Err(BlendRefusal::new(
            "EmptyCurve",
            format!("{what}: a key curve must carry at least one key"),
        ));
    }
    for key in curve {
        if key.t_us < 0 || key.t_us > limit_us {
            return Err(BlendRefusal::new(
                "KeyOutOfRange",
                format!(
                    "{what}: key at {} µs is outside 0..={limit_us} µs",
                    key.t_us
                ),
            ));
        }
    }
    for pair in curve.windows(2) {
        if pair[1].t_us <= pair[0].t_us {
            return Err(BlendRefusal::new(
                "NonMonotonicKeys",
                format!(
                    "{what}: key times must strictly increase ({} then {})",
                    pair[0].t_us, pair[1].t_us
                ),
            ));
        }
    }
    Ok(())
}

impl BlendSpec {
    pub fn parse(text: &str) -> Result<BlendSpec, BlendRefusal> {
        let spec: BlendSpec = serde_json::from_str(text).map_err(|e| {
            BlendRefusal::new(
                "MalformedBlend",
                format!("not a {BLEND_FORMAT} document: {e}"),
            )
        })?;
        if spec.format != BLEND_FORMAT {
            return Err(BlendRefusal::new(
                "MalformedBlend",
                format!("format is \"{}\", expected \"{BLEND_FORMAT}\"", spec.format),
            ));
        }
        Ok(spec)
    }

    pub fn validate(&self) -> Result<(), BlendRefusal> {
        if self.duration_us <= 0 || self.duration_us > MAX_DURATION_US {
            return Err(BlendRefusal::new(
                "DurationOutOfBounds",
                format!(
                    "duration {} µs is outside 1..={MAX_DURATION_US} µs",
                    self.duration_us
                ),
            ));
        }
        let mut names: Vec<&str> = Vec::new();
        for clip in &self.clips {
            if names.contains(&clip.name.as_str()) {
                return Err(BlendRefusal::new(
                    "DuplicateClip",
                    format!("clip name \"{}\" is declared twice", clip.name),
                ));
            }
            names.push(clip.name.as_str());
            for (channel, curve) in &clip.channels {
                check_curve(
                    curve,
                    &format!("clip \"{}\" channel \"{channel}\"", clip.name),
                    self.duration_us,
                )?;
            }
        }
        for track in &self.tracks {
            if !names.contains(&track.clip.as_str()) {
                return Err(BlendRefusal::new(
                    "UnknownClip",
                    format!(
                        "track names clip \"{}\", which the spec does not declare",
                        track.clip
                    ),
                ));
            }
            if track.start_us < 0 || track.start_us > self.duration_us {
                return Err(BlendRefusal::new(
                    "KeyOutOfRange",
                    format!(
                        "track on \"{}\" starts at {} µs, outside the spec duration",
                        track.clip, track.start_us
                    ),
                ));
            }
            check_curve(
                &track.weight,
                &format!("track weight for \"{}\"", track.clip),
                self.duration_us,
            )?;
            if let Some(transition) = &track.transition {
                if transition.window_us <= 0 {
                    return Err(BlendRefusal::new(
                        "KeyOutOfRange",
                        format!(
                            "transition window on \"{}\" must be positive, got {} µs",
                            track.clip, transition.window_us
                        ),
                    ));
                }
                check_curve(
                    &transition.curve,
                    &format!("transition curve for \"{}\"", track.clip),
                    transition.window_us,
                )?;
            }
        }
        for constraint in &self.ik {
            match constraint {
                IkConstraint::TwoBone { name, constraint } => {
                    if constraint.len_a <= 0.0 || constraint.len_b <= 0.0 {
                        return Err(BlendRefusal::new(
                            "InvalidIkConstraint",
                            format!(
                                "two-bone constraint \"{name}\": segment lengths must \
                                 be positive"
                            ),
                        ));
                    }
                }
                IkConstraint::Chain { name, constraint } => {
                    if constraint.positions.len() != constraint.lengths.len() + 1
                        || constraint.lengths.iter().any(|l| *l <= 0.0)
                    {
                        return Err(BlendRefusal::new(
                            "InvalidIkConstraint",
                            format!(
                                "chain constraint \"{name}\": positions must number \
                                 lengths + 1 and lengths must be positive"
                            ),
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    /// Compile to the frozen blend. Pure: the same spec
    /// compiles to the same frozen bytes on every run.
    pub fn compile(&self) -> Result<FrozenBlend, BlendRefusal> {
        self.validate()?;
        let clips: BTreeMap<&str, &Clip> =
            self.clips.iter().map(|c| (c.name.as_str(), c)).collect();
        let mut channel_names: Vec<String> = Vec::new();
        for clip in &self.clips {
            for channel in clip.channels.keys() {
                if !channel_names.contains(channel) {
                    channel_names.push(channel.clone());
                }
            }
        }
        channel_names.sort();

        // Sample times: the fixed step, plus the exact
        // duration when it is not on the step grid.
        let mut times: Vec<i64> = Vec::new();
        let mut t = 0_i64;
        while t < self.duration_us {
            times.push(t);
            t += SAMPLE_US;
        }
        times.push(self.duration_us);

        let mut channels: BTreeMap<String, Vec<i64>> = BTreeMap::new();
        for name in &channel_names {
            channels.insert(name.clone(), Vec::with_capacity(times.len()));
        }
        let mut boundary_max_step: i64 = 0;
        let mut previous: BTreeMap<String, i64> = BTreeMap::new();

        for &t in &times {
            for name in &channel_names {
                let mut normal_sum: i128 = 0;
                let mut normal_weight: i128 = 0;
                let mut additive_sum: i128 = 0;
                for track in &self.tracks {
                    if t < track.start_us {
                        continue;
                    }
                    let clip = clips[track.clip.as_str()];
                    let Some(curve) = clip.channels.get(name) else {
                        continue;
                    };
                    let local = t - track.start_us;
                    let mut weight = i128::from(sample_curve(&track.weight, local));
                    if let Some(transition) = &track.transition {
                        if local < transition.window_us {
                            let factor = i128::from(sample_curve(&transition.curve, local));
                            weight = weight * factor / 1000;
                        }
                    }
                    if weight == 0 {
                        continue;
                    }
                    let value = i128::from(sample_curve(curve, local));
                    match track.mode {
                        BlendMode::Normal => {
                            normal_sum += value * weight;
                            normal_weight += weight;
                        }
                        BlendMode::Additive => {
                            additive_sum += value * weight;
                        }
                    }
                }
                let normal = if normal_weight > 0 {
                    (normal_sum / normal_weight) as i64
                } else {
                    0
                };
                let value = normal + (additive_sum / 1000) as i64;
                if let Some(prev) = previous.get(name) {
                    boundary_max_step = boundary_max_step.max((value - *prev).abs());
                }
                previous.insert(name.clone(), value);
                channels.get_mut(name).expect("channel seeded").push(value);
            }
        }

        let mut frozen_ik: Vec<FrozenIk> = Vec::new();
        for constraint in &self.ik {
            match constraint {
                IkConstraint::TwoBone { name, constraint } => {
                    frozen_ik.push(FrozenIk::TwoBone {
                        name: name.clone(),
                        solution: solve_two_bone(constraint),
                    });
                }
                IkConstraint::Chain { name, constraint } => {
                    frozen_ik.push(FrozenIk::Chain {
                        name: name.clone(),
                        positions: solve_chain(constraint),
                    });
                }
            }
        }

        Ok(FrozenBlend {
            format: format!("{BLEND_FORMAT} frozen"),
            duration_us: self.duration_us,
            sample_us: SAMPLE_US,
            channels,
            ik: frozen_ik,
            boundary_max_step_milli: boundary_max_step,
        })
    }
}

/// Solve a standalone IK request and return the frozen
/// result (the `ik.solve` capability's core).
pub fn solve_request(request: &IkRequest) -> FrozenIk {
    match request {
        IkRequest::TwoBone { constraint } => FrozenIk::TwoBone {
            name: "solve".to_string(),
            solution: solve_two_bone(constraint),
        },
        IkRequest::Chain { constraint } => FrozenIk::Chain {
            name: "solve".to_string(),
            positions: solve_chain(constraint),
        },
    }
}

/// Parse a standalone IK request document.
pub fn parse_request(text: &str) -> Result<IkRequest, BlendRefusal> {
    serde_json::from_str(text).map_err(|e| {
        BlendRefusal::new("MalformedBlend", format!("not an IK request document: {e}"))
    })
}
