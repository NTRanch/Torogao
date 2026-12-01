//! Soft-tissue jiggle stage (Vulkan shader-assets programme,
//! lane V3): deterministic secondary motion for skinned
//! characters, driven by the rig's own skeletal motion.
//!
//! Model: the estate spring model (skill
//! `local-spring-gesture-physics`), NOT an invented one. Each
//! named body region carries one point-mass spring per axis,
//! parameterised exactly as the estate spring contract
//! parameterises springs: by **damping ratio** ζ and
//! **response** (seconds), mapped to physics at unit mass as
//! ω = 2π / response, stiffness k = ω², damping coefficient
//! c = 2ζω. A per-region **mass proxy** divides the spring
//! force (a heavier region responds slower: ω_eff = ω / √m).
//! The integrator is fixed-step at 240 Hz, semi-implicit
//! Euler, and clock-free: the stage consumes clip time and
//! evaluated pose data only — never wall-clock — so a frozen
//! clip deforms identically on every run.
//!
//! Drive: a region's spring chases its **anchor bone's world
//! translation**, sampled from the evaluated pose sequence at
//! the clip's frame rate. The applied per-frame offset is
//! `spring_pos − anchor_pos` (the lag of the mass behind its
//! anchor). Per-vertex displacement is that offset weighted by
//! the vertex's region weight (see [`region_weights`]).
//!
//! Amplitude safety: each region carries an **amplitude cap**
//! (metres). The applied offset is clamped to the cap; when a
//! clamp fires, the simulated state is projected onto the cap
//! sphere around the anchor (velocity unchanged) and the
//! clamp is counted in the census — the clamp is measurable,
//! never silent.
//!
//! Artefact of record: this CPU implementation (f64). The GPU
//! application shader (`shaders/jiggle.comp`) applies the
//! per-frame region offsets this module computes, using the
//! same single multiply-add per region in f32; the f32/f64
//! application agreement bound is stated and tested in this
//! module ([`apply_offsets_f32`]). The simulation itself is
//! never re-implemented on the GPU, so there is exactly one
//! spring integrator in the estate path.
//!
//! Zero-motion identity: with a static anchor trajectory, or
//! with every region's amplitude cap at zero, the displaced
//! positions are bit-identical to the skinned positions. (The
//! estate spring contract refuses a literal zero stiffness —
//! response below 0.05 s is out of range by contract — so the
//! identity controls are stated in the parameterisation's own
//! terms: static drive, and cap = 0.)

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::math::V3;

/// Document format stamp for a jiggle set.
pub const JIGGLE_FORMAT: &str = "torogao-jiggle/1";
/// Fixed integrator rate (Hz), per the estate spring model.
pub const SUBSTEP_HZ: f64 = 240.0;
/// Canonical clip frame interval (60 Hz), the estate rate.
pub const CLIP_FRAME_DT: f64 = 1.0 / 60.0;
/// Maximum regions the GPU application shader (`jiggle.comp`)
/// consumes in one pass. The CPU path is unbounded.
pub const GPU_MAX_REGIONS: usize = 4;

/// Spring parameters for one region, as data. Named, typed,
/// ranged — the doctrine surface: this block is what a human
/// tunes by hand and what code sets to surgical precision.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpringParams {
    /// Damping ratio ζ. 1.0 = critically damped (no
    /// overshoot); below 1.0 the region oscillates.
    pub damping_ratio: f64,
    /// Response in seconds (how quickly the mass reaches its
    /// target; settle time emerges). Contract range
    /// [0.05, 10.0] — below 0.05 s the 240 Hz integrator
    /// cannot represent the spring (estate spring contract).
    pub response_seconds: f64,
    /// Mass proxy (> 0). Divides the spring force.
    pub mass_proxy: f64,
    /// Amplitude cap in metres (≥ 0). The applied offset
    /// never exceeds it; 0 disables the region exactly.
    pub amplitude_cap_m: f64,
}

impl SpringParams {
    /// Angular frequency ω = 2π / response.
    pub fn omega(&self) -> f64 {
        2.0 * std::f64::consts::PI / self.response_seconds
    }
    /// Stiffness k = ω² (unit mass).
    pub fn stiffness(&self) -> f64 {
        self.omega() * self.omega()
    }
    /// Damping coefficient c = 2ζω (unit mass).
    pub fn damping(&self) -> f64 {
        2.0 * self.damping_ratio * self.omega()
    }
}

/// One named soft-tissue region.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JiggleRegion {
    /// Region name (e.g. `"chest"`). Unique within a set.
    pub name: String,
    /// The bone whose world translation drives the spring.
    pub anchor_bone: String,
    /// Skeleton bones whose skin influence defines the
    /// region's per-vertex weights.
    pub bones: Vec<String>,
    /// The region's spring parameters.
    pub params: SpringParams,
}

/// A jiggle set: the `torogao-jiggle/1` document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JiggleSet {
    /// Format stamp; must equal [`JIGGLE_FORMAT`].
    pub format: String,
    /// Regions, in document order (also the GPU slot order).
    pub regions: Vec<JiggleRegion>,
}

/// Why a jiggle set, trajectory, or run was refused. Fail
/// closed, by name — never a clamped or repaired input.
#[derive(Debug, Clone, PartialEq)]
pub enum JiggleError {
    /// Wrong or missing format stamp.
    BadFormat(String),
    /// A parameter is non-finite or outside its contract
    /// range.
    ParamOutOfRange {
        /// Region the parameter belongs to.
        region: String,
        /// Parameter name.
        param: &'static str,
        /// The offending value.
        value: f64,
    },
    /// Two regions share a name.
    DuplicateRegion(String),
    /// A region names no bones.
    EmptyRegion(String),
    /// The frame interval is not an integer number of
    /// 240 Hz substeps.
    NonIntegralSubsteps(f64),
    /// Anchor trajectory length disagrees with the region
    /// count or is empty.
    TrajectoryShape {
        /// What was expected.
        expected: String,
        /// What was given.
        got: String,
    },
}

impl std::fmt::Display for JiggleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            JiggleError::BadFormat(s) => write!(f, "jiggle: bad format stamp {s:?}"),
            JiggleError::ParamOutOfRange {
                region,
                param,
                value,
            } => write!(f, "jiggle: region {region}: {param} = {value} out of range"),
            JiggleError::DuplicateRegion(n) => write!(f, "jiggle: duplicate region {n:?}"),
            JiggleError::EmptyRegion(n) => write!(f, "jiggle: region {n:?} names no bones"),
            JiggleError::NonIntegralSubsteps(dt) => {
                write!(
                    f,
                    "jiggle: frame dt {dt} is not an integer count of 240 Hz substeps"
                )
            }
            JiggleError::TrajectoryShape { expected, got } => {
                write!(
                    f,
                    "jiggle: trajectory shape: expected {expected}, got {got}"
                )
            }
        }
    }
}

impl std::error::Error for JiggleError {}

impl JiggleSet {
    /// Parse and validate a `torogao-jiggle/1` document.
    pub fn parse_document(bytes: &[u8]) -> Result<JiggleSet, JiggleError> {
        let set: JiggleSet = serde_json::from_slice(bytes)
            .map_err(|e| JiggleError::BadFormat(format!("parse: {e}")))?;
        set.validate()?;
        Ok(set)
    }

    /// Validate stamps, uniqueness, and parameter ranges.
    pub fn validate(&self) -> Result<(), JiggleError> {
        if self.format != JIGGLE_FORMAT {
            return Err(JiggleError::BadFormat(self.format.clone()));
        }
        let mut names: Vec<&str> = Vec::with_capacity(self.regions.len());
        for region in &self.regions {
            if names.contains(&region.name.as_str()) {
                return Err(JiggleError::DuplicateRegion(region.name.clone()));
            }
            names.push(region.name.as_str());
            if region.bones.is_empty() {
                return Err(JiggleError::EmptyRegion(region.name.clone()));
            }
            let p = &region.params;
            let check = |param: &'static str, value: f64, ok: bool| -> Result<(), JiggleError> {
                if !value.is_finite() || !ok {
                    return Err(JiggleError::ParamOutOfRange {
                        region: region.name.clone(),
                        param,
                        value,
                    });
                }
                Ok(())
            };
            check(
                "damping_ratio",
                p.damping_ratio,
                (0.0..=2.0).contains(&p.damping_ratio) && p.damping_ratio > 0.0,
            )?;
            check(
                "response_seconds",
                p.response_seconds,
                (0.05..=10.0).contains(&p.response_seconds),
            )?;
            check("mass_proxy", p.mass_proxy, p.mass_proxy > 0.0)?;
            check(
                "amplitude_cap_m",
                p.amplitude_cap_m,
                p.amplitude_cap_m >= 0.0,
            )?;
        }
        Ok(())
    }
}

/// Per-vertex region weights for one mesh: for each vertex,
/// for each region, the summed skin weight over the region's
/// bones, clamped to [0, 1]. The convention: a vertex fully
/// skinned to a region's bones carries the region's full
/// offset; partial influence carries it partially.
///
/// `joint_bone_names[j]` is the skeleton bone name of skin
/// joint `j`; `joints`/`weights` are the mesh's per-vertex
/// JOINTS_0 / WEIGHTS_0 rows.
pub fn region_weights(
    set: &JiggleSet,
    joint_bone_names: &[String],
    joints: &[[u16; 4]],
    weights: &[[f32; 4]],
) -> Vec<Vec<f32>> {
    let bone_in_region: Vec<Vec<bool>> = set
        .regions
        .iter()
        .map(|region| {
            joint_bone_names
                .iter()
                .map(|bone| region.bones.iter().any(|b| b == bone))
                .collect()
        })
        .collect();
    joints
        .iter()
        .zip(weights.iter())
        .map(|(js, ws)| {
            set.regions
                .iter()
                .enumerate()
                .map(|(r, _)| {
                    let mut sum = 0.0_f32;
                    for slot in 0..4 {
                        let j = js[slot] as usize;
                        if j < joint_bone_names.len() && bone_in_region[r][j] {
                            sum += ws[slot];
                        }
                    }
                    sum.clamp(0.0, 1.0)
                })
                .collect()
        })
        .collect()
}

/// The result of one simulation run: per-frame applied
/// region offsets and the run's displacement census.
#[derive(Debug, Clone, PartialEq)]
pub struct JiggleRun {
    /// `offsets[frame][region]` — applied (post-cap) offset
    /// in metres, world space.
    pub offsets: Vec<Vec<V3>>,
    /// Frames where at least one region's raw offset
    /// exceeded its cap and was clamped (measurable clamp).
    pub clamp_events: usize,
    /// Largest raw (pre-cap) offset magnitude seen, metres.
    pub max_raw_offset_m: f64,
}

/// Simulate the stage over an anchor trajectory.
///
/// `anchors[region][frame]` is the region anchor bone's
/// world translation at each clip frame; all regions share
/// the frame count. `frame_dt` must be an integer number of
/// 240 Hz substeps (the canonical 60 Hz clip rate is 4).
/// Between frame samples the anchor is linearly interpolated
/// at substep times. The state starts at rest on the first
/// anchor sample, so frame 0's offset is exactly zero.
pub fn simulate(
    set: &JiggleSet,
    anchors: &[Vec<V3>],
    frame_dt: f64,
) -> Result<JiggleRun, JiggleError> {
    set.validate()?;
    let regions = set.regions.len();
    if anchors.len() != regions {
        return Err(JiggleError::TrajectoryShape {
            expected: format!("{regions} region trajectories"),
            got: format!("{} region trajectories", anchors.len()),
        });
    }
    let frames = anchors.first().map_or(0, |a| a.len());
    if frames == 0 || anchors.iter().any(|a| a.len() != frames) {
        return Err(JiggleError::TrajectoryShape {
            expected: "equal, non-zero frame counts".to_string(),
            got: format!(
                "frame counts {:?}",
                anchors.iter().map(|a| a.len()).collect::<Vec<_>>()
            ),
        });
    }
    let substeps_f = frame_dt * SUBSTEP_HZ;
    let substeps = substeps_f.round();
    if (substeps_f - substeps).abs() > 1e-9 || substeps < 1.0 {
        return Err(JiggleError::NonIntegralSubsteps(frame_dt));
    }
    let substeps = substeps as usize;
    let h = frame_dt / substeps as f64;

    let anchor_at = |region: usize, frame: usize, frac: f64| -> V3 {
        let a = anchors[region][frame];
        if frame + 1 >= frames || frac == 0.0 {
            return a;
        }
        let b = anchors[region][frame + 1];
        a.plus(b.minus(a).scale(frac))
    };

    let mut pos: Vec<V3> = anchors.iter().map(|a| a[0]).collect();
    let mut vel: Vec<V3> = vec![V3::new(0.0, 0.0, 0.0); regions];
    let mut offsets: Vec<Vec<V3>> = Vec::with_capacity(frames);
    let mut clamp_events = 0_usize;
    let mut max_raw = 0.0_f64;

    for frame in 0..frames {
        // Record this frame's applied offset (post-cap), and
        // project the state when a clamp fires.
        let frame_anchors: Vec<V3> = anchors.iter().map(|a| a[frame]).collect();
        let mut frame_offsets = Vec::with_capacity(regions);
        for r in 0..regions {
            let anchor = frame_anchors[r];
            let raw = pos[r].minus(anchor);
            let len = raw.length();
            if len > max_raw {
                max_raw = len;
            }
            let cap = set.regions[r].params.amplitude_cap_m;
            if len > cap {
                let applied = if len > 0.0 { raw.scale(cap / len) } else { raw };
                pos[r] = anchor.plus(applied);
                frame_offsets.push(applied);
                clamp_events += 1;
            } else {
                frame_offsets.push(raw);
            }
        }
        offsets.push(frame_offsets);
        if frame + 1 == frames {
            break;
        }
        // Advance to the next frame sample at 240 Hz.
        for step in 0..substeps {
            let frac = (step + 1) as f64 / substeps as f64;
            for r in 0..regions {
                let p = &set.regions[r].params;
                let anchor = anchor_at(r, frame, frac);
                let k = p.stiffness();
                let c = p.damping();
                let m = p.mass_proxy;
                let disp = pos[r].minus(anchor);
                let force = disp.scale(-k).minus(vel[r].scale(c));
                let acc = force.scale(1.0 / m);
                vel[r] = vel[r].plus(acc.scale(h));
                pos[r] = pos[r].plus(vel[r].scale(h));
            }
        }
    }
    Ok(JiggleRun {
        offsets,
        clamp_events,
        max_raw_offset_m: max_raw,
    })
}

/// Apply per-frame region offsets to skinned positions
/// (f64, the artefact of record). `weights[v][r]` comes from
/// [`region_weights`]. Returns displaced positions per frame.
pub fn apply_offsets(skinned: &[V3], weights: &[Vec<f64>], run: &JiggleRun) -> Vec<Vec<V3>> {
    run.offsets
        .iter()
        .map(|frame_offsets| {
            skinned
                .iter()
                .zip(weights.iter())
                .map(|(p, ws)| {
                    let mut out = *p;
                    for (r, w) in ws.iter().enumerate() {
                        if *w != 0.0 {
                            out = out.plus(frame_offsets[r].scale(*w));
                        }
                    }
                    out
                })
                .collect()
        })
        .collect()
}

/// Apply per-frame region offsets in f32, mirroring
/// `shaders/jiggle.comp` operation-for-operation (one
/// multiply-add per region, in region order). This is the
/// CPU witness for the GPU application's arithmetic.
pub fn apply_offsets_f32(
    skinned: &[[f32; 3]],
    weights: &[Vec<f32>],
    offsets: &[V3],
) -> Vec<[f32; 3]> {
    skinned
        .iter()
        .zip(weights.iter())
        .map(|(p, ws)| {
            let mut out = *p;
            for (r, w) in ws.iter().enumerate() {
                let o = offsets[r].to_f32();
                out[0] += o[0] * w;
                out[1] += o[1] * w;
                out[2] += o[2] * w;
            }
            out
        })
        .collect()
}

/// Displacement census over displaced frames: per-frame
/// (max, mean) displacement magnitude in metres, plus the
/// run's global max.
#[derive(Debug, Clone, PartialEq)]
pub struct DisplacementCensus {
    /// `(max, mean)` displacement per frame, metres.
    pub per_frame: Vec<(f64, f64)>,
    /// Largest displacement anywhere in the run, metres.
    pub global_max_m: f64,
}

/// Census the displacement between skinned and displaced
/// positions.
pub fn displacement_census(skinned: &[V3], displaced: &[Vec<V3>]) -> DisplacementCensus {
    let mut per_frame = Vec::with_capacity(displaced.len());
    let mut global_max = 0.0_f64;
    for frame in displaced {
        let mut max = 0.0_f64;
        let mut sum = 0.0_f64;
        for (p, d) in skinned.iter().zip(frame.iter()) {
            let len = d.minus(*p).length();
            if len > max {
                max = len;
            }
            sum += len;
        }
        let mean = if skinned.is_empty() {
            0.0
        } else {
            sum / skinned.len() as f64
        };
        if max > global_max {
            global_max = max;
        }
        per_frame.push((max, mean));
    }
    DisplacementCensus {
        per_frame,
        global_max_m: global_max,
    }
}

/// SHA-256 over a displaced frame stream (f64 bit patterns,
/// frame-major). The twin-run identity witness.
pub fn displaced_hash(frames: &[Vec<V3>]) -> String {
    let mut hasher = Sha256::new();
    for frame in frames {
        for p in frame {
            hasher.update(p.x.to_bits().to_le_bytes());
            hasher.update(p.y.to_bits().to_le_bytes());
            hasher.update(p.z.to_bits().to_le_bytes());
        }
    }
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(damping: f64, response: f64, mass: f64, cap: f64) -> SpringParams {
        SpringParams {
            damping_ratio: damping,
            response_seconds: response,
            mass_proxy: mass,
            amplitude_cap_m: cap,
        }
    }

    fn one_region(p: SpringParams) -> JiggleSet {
        JiggleSet {
            format: JIGGLE_FORMAT.to_string(),
            regions: vec![JiggleRegion {
                name: "chest".to_string(),
                anchor_bone: "mixamorig_Spine2".to_string(),
                bones: vec![
                    "mixamorig_Spine1".to_string(),
                    "mixamorig_Spine2".to_string(),
                ],
                params: p,
            }],
        }
    }

    fn step_trajectory(frames: usize, step_frame: usize, step: V3) -> Vec<Vec<V3>> {
        vec![
            (0..frames)
                .map(|f| {
                    if f < step_frame {
                        V3::new(0.0, 0.0, 0.0)
                    } else {
                        step
                    }
                })
                .collect(),
        ]
    }

    /// Independent reference: the same spring ODE integrated
    /// with RK4 at 2400 Hz. Shares no code with `simulate`'s
    /// integrator beyond the parameter mapping.
    fn rk4_reference(p: &SpringParams, anchors: &[V3], frame_dt: f64) -> Vec<V3> {
        let h = frame_dt / 40.0; // 2400 Hz at 60 fps frames
        let frames = anchors.len();
        let anchor_at = |t_frame: f64| -> V3 {
            let i = t_frame.floor() as usize;
            if i + 1 >= frames {
                return anchors[frames - 1];
            }
            let frac = t_frame - i as f64;
            anchors[i].plus(anchors[i + 1].minus(anchors[i]).scale(frac))
        };
        let deriv = |pos: V3, vel: V3, anchor: V3| -> (V3, V3) {
            let acc = pos
                .minus(anchor)
                .scale(-p.stiffness())
                .minus(vel.scale(p.damping()))
                .scale(1.0 / p.mass_proxy);
            (vel, acc)
        };
        let mut pos = anchors[0];
        let mut vel = V3::new(0.0, 0.0, 0.0);
        let mut out = Vec::with_capacity(frames);
        for (frame, &anchor) in anchors.iter().enumerate() {
            out.push(pos.minus(anchor));
            if frame + 1 == frames {
                break;
            }
            for s in 0..40 {
                let t = frame as f64 + (s as f64) / 40.0;
                let a1 = anchor_at(t);
                let (k1v, k1a) = deriv(pos, vel, a1);
                let a2 = anchor_at(t + 0.5 / 40.0);
                let (k2v, k2a) = deriv(
                    pos.plus(k1v.scale(h / 2.0)),
                    vel.plus(k1a.scale(h / 2.0)),
                    a2,
                );
                let (k3v, k3a) = deriv(
                    pos.plus(k2v.scale(h / 2.0)),
                    vel.plus(k2a.scale(h / 2.0)),
                    a2,
                );
                let a3 = anchor_at(t + 1.0 / 40.0);
                let (k4v, k4a) = deriv(pos.plus(k3v.scale(h)), vel.plus(k3a.scale(h)), a3);
                pos = pos.plus(
                    k1v.plus(k2v.scale(2.0))
                        .plus(k3v.scale(2.0))
                        .plus(k4v)
                        .scale(h / 6.0),
                );
                vel = vel.plus(
                    k1a.plus(k2a.scale(2.0))
                        .plus(k3a.scale(2.0))
                        .plus(k4a)
                        .scale(h / 6.0),
                );
            }
        }
        out
    }

    #[test]
    fn static_anchor_is_exact_identity() {
        // Planted control: no drive motion => no deformation,
        // bit for bit.
        let set = one_region(params(0.7, 0.35, 1.0, 0.05));
        let anchors = vec![vec![V3::new(0.1, 1.2, 0.0); 30]];
        let run = simulate(&set, &anchors, CLIP_FRAME_DT).expect("simulate");
        assert!(run.offsets.iter().flatten().all(|o| o.length() == 0.0));
        assert_eq!(run.clamp_events, 0);
        let skinned = vec![V3::new(0.3, 1.1, 0.2), V3::new(-0.2, 0.9, 0.1)];
        let weights = vec![vec![1.0], vec![0.5]];
        let displaced = apply_offsets(&skinned, &weights, &run);
        assert!(displaced.iter().all(|f| *f == skinned));
    }

    #[test]
    fn zero_cap_is_exact_identity_under_motion() {
        // Planted control: cap = 0 clamps every applied
        // offset to exactly zero, however hard the drive.
        let set = one_region(params(0.5, 0.3, 1.0, 0.0));
        let anchors = step_trajectory(60, 10, V3::new(0.2, 0.0, 0.0));
        let run = simulate(&set, &anchors, CLIP_FRAME_DT).expect("simulate");
        assert!(run.offsets.iter().flatten().all(|o| o.length() == 0.0));
        assert!(run.clamp_events > 0, "clamp must be measurable");
        assert!(run.max_raw_offset_m > 0.0);
    }

    #[test]
    fn step_response_matches_rk4_reference() {
        // Planted control: a known impulse (anchor step)
        // produces deformation whose peak and trajectory
        // match an independent RK4 integration of the same
        // ODE. Stated bound, before running: peak within 3%,
        // per-sample |Δ| <= 2.5 mm over the first second.
        let p = params(0.6, 0.35, 1.2, 10.0);
        let set = one_region(p);
        let frames = 120;
        let anchors = step_trajectory(frames, 10, V3::new(0.05, 0.0, 0.0));
        let run = simulate(&set, &anchors, CLIP_FRAME_DT).expect("simulate");
        let got: Vec<V3> = run.offsets.iter().map(|f| f[0]).collect();
        let want = rk4_reference(&p, &anchors[0], CLIP_FRAME_DT);
        let peak_got = got.iter().map(|o| o.length()).fold(0.0_f64, f64::max);
        let peak_want = want.iter().map(|o| o.length()).fold(0.0_f64, f64::max);
        assert!(
            peak_want > 0.04,
            "reference must actually move (peak {peak_want})"
        );
        let peak_err = (peak_got - peak_want).abs() / peak_want;
        assert!(
            peak_err <= 0.03,
            "peak err {peak_err:.4} (got {peak_got}, want {peak_want})"
        );
        for f in 0..60 {
            let d = got[f].minus(want[f]).length();
            assert!(d <= 0.0025, "frame {f}: |Δ| {d} m exceeds 2.5 mm bound");
        }
        // Decay: one second after the step the offset has
        // largely settled (underdamped ζ=0.6, response 0.35).
        let late = got[119].length();
        assert!(
            late < peak_got * 0.05,
            "decay: late {late} vs peak {peak_got}"
        );
    }

    #[test]
    fn amplitude_cap_clamps_and_is_measured() {
        // Planted control: an over-cap drive clamps the
        // applied offset at exactly the cap.
        let cap = 0.01;
        let set = one_region(params(0.5, 0.3, 1.0, cap));
        let anchors = step_trajectory(90, 5, V3::new(1.0, 0.0, 0.0));
        let run = simulate(&set, &anchors, CLIP_FRAME_DT).expect("simulate");
        for frame in &run.offsets {
            assert!(
                frame[0].length() <= cap + 1e-12,
                "applied {} > cap",
                frame[0].length()
            );
        }
        let peak = run
            .offsets
            .iter()
            .map(|f| f[0].length())
            .fold(0.0_f64, f64::max);
        assert!(
            (peak - cap).abs() <= 1e-9,
            "peak applied {peak} must equal cap {cap}"
        );
        assert!(run.clamp_events > 0);
        assert!(
            run.max_raw_offset_m > cap,
            "raw must exceed cap for the control to bite"
        );
    }

    #[test]
    fn twin_run_is_byte_identical() {
        // Planted control: fixed clip + parameters => the
        // displaced stream hashes identically across runs.
        let set = one_region(params(0.8, 0.4, 1.1, 0.03));
        let frames = 90;
        let anchors: Vec<Vec<V3>> = vec![
            (0..frames)
                .map(|f| {
                    let t = f as f64 / 60.0;
                    V3::new(0.02 * (2.0 * t).sin(), 1.2 + 0.005 * (4.0 * t).sin(), 0.0)
                })
                .collect(),
        ];
        let skinned = vec![
            V3::new(0.15, 1.25, 0.05),
            V3::new(-0.15, 1.25, 0.05),
            V3::new(0.0, 1.0, 0.0),
        ];
        let weights = vec![vec![1.0], vec![1.0], vec![0.25]];
        let run1 = simulate(&set, &anchors, CLIP_FRAME_DT).expect("run1");
        let run2 = simulate(&set, &anchors, CLIP_FRAME_DT).expect("run2");
        let d1 = apply_offsets(&skinned, &weights, &run1);
        let d2 = apply_offsets(&skinned, &weights, &run2);
        assert_eq!(d1, d2);
        assert_eq!(displaced_hash(&d1), displaced_hash(&d2));
        let skinned_stream = vec![skinned];
        assert_ne!(displaced_hash(&d1), displaced_hash(&skinned_stream));
    }

    #[test]
    fn region_weights_follow_skin_influence() {
        let set = one_region(params(1.0, 0.4, 1.0, 0.05));
        let joint_bones = vec![
            "mixamorig_Spine1".to_string(),
            "mixamorig_Spine2".to_string(),
            "mixamorig_Head".to_string(),
        ];
        let joints = [[0_u16, 2, 0, 0], [1, 0, 2, 0]];
        let weights = [[0.75_f32, 0.25, 0.0, 0.0], [0.5, 0.5, 0.0, 0.0]];
        let w = region_weights(&set, &joint_bones, &joints, &weights);
        assert_eq!(w[0], vec![0.75]);
        assert_eq!(w[1], vec![1.0]);
    }

    #[test]
    fn f32_application_agrees_with_f64_within_stated_bound() {
        // The GPU application (jiggle.comp) performs the f32
        // arithmetic mirrored here. Stated bound, before
        // running: per-vertex |Δ| <= 2e-6 m on unit-scale data.
        let skinned64 = vec![V3::new(0.123, 1.234, -0.345), V3::new(-0.5, 0.75, 0.25)];
        let skinned32: Vec<[f32; 3]> = skinned64.iter().map(|p| p.to_f32()).collect();
        let w64 = vec![vec![0.8], vec![0.3]];
        let w32 = vec![vec![0.8_f32], vec![0.3_f32]];
        let offsets = vec![V3::new(0.021, -0.013, 0.007)];
        let run = JiggleRun {
            offsets: vec![offsets.clone()],
            clamp_events: 0,
            max_raw_offset_m: 0.0,
        };
        let d64 = apply_offsets(&skinned64, &w64, &run);
        let d32 = apply_offsets_f32(&skinned32, &w32, &offsets);
        for v in 0..2 {
            let delta = d64[0][v].minus(V3::from_f32(d32[v])).length();
            assert!(
                delta <= 2e-6,
                "vertex {v}: |Δ| {delta} exceeds 2e-6 m bound"
            );
        }
    }

    #[test]
    fn invalid_parameters_are_refused_by_name() {
        let mut set = one_region(params(1.0, 0.01, 1.0, 0.05));
        assert!(matches!(
            set.validate(),
            Err(JiggleError::ParamOutOfRange {
                param: "response_seconds",
                ..
            })
        ));
        set = one_region(params(1.0, 0.4, 1.0, 0.05));
        set.format = "bogus".to_string();
        assert!(matches!(set.validate(), Err(JiggleError::BadFormat(_))));
        let anchors = vec![vec![V3::new(0.0, 0.0, 0.0); 4]];
        let set = one_region(params(1.0, 0.4, 1.0, 0.05));
        assert!(matches!(
            simulate(&set, &anchors, 1.0 / 50.0),
            Err(JiggleError::NonIntegralSubsteps(_))
        ));
    }

    #[test]
    fn document_round_trips() {
        let set = one_region(params(0.7, 0.35, 1.0, 0.04));
        let bytes = serde_json::to_vec(&set).expect("serialize");
        let back = JiggleSet::parse_document(&bytes).expect("parse");
        assert_eq!(set, back);
    }
}
