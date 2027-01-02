//! Estate compatibility surface: mammory's parameters and
//! outputs in the contracts the estate's applications already
//! speak, so the model is usable by them immediately.
//!
//! - **torogao** — the render3d jiggle stage's spring contract
//!   (`torogao-jiggle/1`): regions parameterised by damping
//!   ratio ζ and response seconds, simulated at fixed 240 Hz
//!   substeps. [`SwayModel::spring_params`] reduces a sway
//!   model's tuned modal matrices to that parameterisation,
//!   and this module carries the contract's document,
//!   validation, simulation, region-weight, and offset
//!   application shapes (mirrored from torogao-render3d's
//!   jiggle module, the artefact of record) so a mammory-driven
//!   region can be set up, run, and read back through the same
//!   contract without a further adaptation project.
//! - **ardor** — the authoring MCP's data shapes: a mammory
//!   parameter set (volume × garment condition, tuning, gates,
//!   drive inputs) carried in an ardor authoring document
//!   (scene-3d/1 authoring form; the parameter object rides in
//!   the character node's block, the form ardor's validator
//!   admits), parsed into a model and serialized back out.
//! - **ache** — the haptics server's signal shape
//!   (`ache.pattern/v1`, function `Sway`): mammory motion
//!   state (per-region displacement/velocity) converted to
//!   pattern documents under a caller-supplied ceiling.
//!   Conversion produces data only — ache's gates (master off
//!   by default, over-ceiling refusal) are respected, never
//!   weakened: a ceiling above the pattern scale is refused,
//!   not clamped.
//! - **smoulder** — the take-document shape its seam reads:
//!   a `mammory-take/1` document mirroring the `torogao-take/1`
//!   envelope and hash discipline. A full `torogao-take/1`
//!   document embeds a torogao session save, which mammory
//!   cannot mint; that target-side step is a named residual
//!   in the programme record, not a silent gap.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::model::{Coords19, POINTS};
use crate::{BreastSide, Condition, SwayError, SwayModel};

// ---------------------------------------------------------------------------
// torogao jiggle contract (torogao-jiggle/1)
// ---------------------------------------------------------------------------

/// Document format stamp for a jiggle set.
pub const JIGGLE_FORMAT: &str = "torogao-jiggle/1";
/// Fixed integrator rate (Hz), per the estate spring model.
pub const SUBSTEP_HZ: f64 = 240.0;
/// The sway model's per-point displacement bound (m), used as
/// the amplitude cap when a model is expressed as a jiggle
/// region.
pub const SWAY_AMPLITUDE_CAP_M: f64 = 0.10;

/// A 3D vector in metres, world/thorax space (the shape
/// torogao's math layer uses: `{x, y, z}`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct V3 {
    /// Left axis.
    pub x: f64,
    /// Up axis.
    pub y: f64,
    /// Forward axis.
    pub z: f64,
}

impl V3 {
    /// Creates a vector.
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    fn plus(self, o: V3) -> V3 {
        V3::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }

    fn minus(self, o: V3) -> V3 {
        V3::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }

    fn scale(self, s: f64) -> V3 {
        V3::new(self.x * s, self.y * s, self.z * s)
    }

    fn length(self) -> f64 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }
}

impl From<[f64; 3]> for V3 {
    fn from(a: [f64; 3]) -> Self {
        Self::new(a[0], a[1], a[2])
    }
}

/// Spring parameters for one region, in the estate spring
/// contract's parameterisation: damping ratio ζ and response
/// seconds at unit mass, mapped to physics as ω = 2π/response,
/// stiffness k = ω², damping coefficient c = 2ζω. A per-region
/// mass proxy divides the spring force.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpringParams {
    /// Damping ratio ζ, contract range (0, 2]. 1.0 is critically damped.
    pub damping_ratio: f64,
    /// Response in seconds, contract range [0.05, 10.0].
    pub response_seconds: f64,
    /// Mass proxy (> 0). Divides the spring force.
    pub mass_proxy: f64,
    /// Amplitude cap in metres (≥ 0). 0 disables the region exactly.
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

/// One named soft-tissue region in a jiggle set.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JiggleRegion {
    /// Region name, unique within a set.
    pub name: String,
    /// The bone whose world translation drives the spring.
    pub anchor_bone: String,
    /// Skeleton bones whose skin influence defines the region's weights.
    pub bones: Vec<String>,
    /// The region's spring parameters.
    pub params: SpringParams,
}

/// A jiggle set: the `torogao-jiggle/1` document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JiggleSet {
    /// Format stamp; must equal [`JIGGLE_FORMAT`].
    pub format: String,
    /// Regions, in document order.
    pub regions: Vec<JiggleRegion>,
}

impl JiggleSet {
    /// Parses and validates a `torogao-jiggle/1` document.
    pub fn parse_document(bytes: &[u8]) -> Result<JiggleSet, SwayError> {
        let set: JiggleSet = serde_json::from_slice(bytes).map_err(|e| {
            SwayError::InvalidArgument(format!("jiggle: bad format stamp: parse: {e}"))
        })?;
        set.validate()?;
        Ok(set)
    }

    /// Validates stamps, uniqueness, and parameter ranges,
    /// under the same rules (and refusal texts) as the
    /// torogao-render3d jiggle module.
    pub fn validate(&self) -> Result<(), SwayError> {
        if self.format != JIGGLE_FORMAT {
            return Err(SwayError::InvalidArgument(format!(
                "jiggle: bad format stamp {:?}",
                self.format
            )));
        }
        let mut names: Vec<&str> = Vec::with_capacity(self.regions.len());
        for region in &self.regions {
            if names.contains(&region.name.as_str()) {
                return Err(SwayError::InvalidArgument(format!(
                    "jiggle: duplicate region {:?}",
                    region.name
                )));
            }
            names.push(region.name.as_str());
            if region.bones.is_empty() {
                return Err(SwayError::InvalidArgument(format!(
                    "jiggle: region {:?} names no bones",
                    region.name
                )));
            }
            let p = &region.params;
            let check = |param: &'static str, value: f64, ok: bool| -> Result<(), SwayError> {
                if !value.is_finite() || !ok {
                    return Err(SwayError::InvalidArgument(format!(
                        "jiggle: region {}: {param} = {value} out of range",
                        region.name
                    )));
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

    /// Canonical serialization (the byte form the round-trip
    /// proof checks).
    pub fn to_canonical_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("a typed jiggle set always serializes")
    }
}

/// The result of one jiggle simulation run.
#[derive(Clone, Debug, PartialEq)]
pub struct JiggleRun {
    /// `offsets[frame][region]` — applied (post-cap) offset in metres.
    pub offsets: Vec<Vec<V3>>,
    /// Region-frame clamps that fired (measurable, never silent).
    pub clamp_events: usize,
    /// Largest raw (pre-cap) offset magnitude seen, metres.
    pub max_raw_offset_m: f64,
}

/// Simulates the jiggle stage over an anchor trajectory, under
/// the contract's integrator: fixed 240 Hz substeps,
/// semi-implicit Euler, anchor linearly interpolated between
/// frame samples, state starting at rest on the first anchor
/// sample (frame 0's offset is exactly zero), amplitude cap
/// applied with state projection and counted.
///
/// `anchors[region][frame]` is the region anchor bone's world
/// translation at each clip frame; `frame_dt` must be an
/// integer number of 240 Hz substeps.
pub fn simulate_jiggle(
    set: &JiggleSet,
    anchors: &[Vec<V3>],
    frame_dt: f64,
) -> Result<JiggleRun, SwayError> {
    set.validate()?;
    let regions = set.regions.len();
    if anchors.len() != regions {
        return Err(SwayError::InvalidArgument(format!(
            "jiggle: trajectory shape: expected {regions} region trajectories, got {} region trajectories",
            anchors.len()
        )));
    }
    let frames = anchors.first().map_or(0, |a| a.len());
    if frames == 0 || anchors.iter().any(|a| a.len() != frames) {
        return Err(SwayError::InvalidArgument(format!(
            "jiggle: trajectory shape: expected equal, non-zero frame counts, got frame counts {:?}",
            anchors.iter().map(|a| a.len()).collect::<Vec<_>>()
        )));
    }
    let substeps_f = frame_dt * SUBSTEP_HZ;
    let substeps = substeps_f.round();
    if (substeps_f - substeps).abs() > 1e-9 || substeps < 1.0 {
        return Err(SwayError::InvalidArgument(format!(
            "jiggle: frame dt {frame_dt} is not an integer count of 240 Hz substeps"
        )));
    }
    let substeps = substeps as usize;
    let h = frame_dt / substeps as f64;

    // Frame-major view of the trajectories (built by push-fold,
    // so the frame loop below iterates rather than indexes).
    let mut by_frame: Vec<Vec<V3>> = (0..frames).map(|_| Vec::with_capacity(regions)).collect();
    for traj in anchors {
        for (f, v) in traj.iter().enumerate() {
            by_frame[f].push(*v);
        }
    }
    let anchor_at = |region: usize, frame: usize, frac: f64| -> V3 {
        let a = by_frame[frame][region];
        if frame + 1 >= frames || frac == 0.0 {
            return a;
        }
        let b = by_frame[frame + 1][region];
        a.plus(b.minus(a).scale(frac))
    };

    let mut pos: Vec<V3> = anchors.iter().map(|a| a[0]).collect();
    let mut vel: Vec<V3> = vec![V3::default(); regions];
    let mut offsets: Vec<Vec<V3>> = Vec::with_capacity(frames);
    let mut clamp_events = 0_usize;
    let mut max_raw = 0.0_f64;

    for (frame, frame_anchors) in by_frame.iter().enumerate() {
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

/// Per-vertex region weights for one mesh: for each vertex,
/// for each region, the summed skin weight over the region's
/// bones, clamped to [0, 1] (the jiggle contract's convention).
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

/// Applies per-frame region offsets to skinned positions
/// (f64): `displaced[frame][vertex]`.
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

/// Builds a one-region jiggle set from a sway model: the
/// region's spring is the model's ζ/response reduction
/// ([`SwayModel::spring_params`]).
pub fn jiggle_set_for_model(
    model: &SwayModel,
    region_name: &str,
    anchor_bone: &str,
    bones: Vec<String>,
) -> JiggleSet {
    JiggleSet {
        format: JIGGLE_FORMAT.to_owned(),
        regions: vec![JiggleRegion {
            name: region_name.to_owned(),
            anchor_bone: anchor_bone.to_owned(),
            bones,
            params: model.spring_params(),
        }],
    }
}

// ---------------------------------------------------------------------------
// ardor authoring shapes
// ---------------------------------------------------------------------------

/// The scene document format ardor's authoring surface builds
/// and validates.
pub const ARDOR_SCENE_FORMAT: &str = "scene-3d/1";

/// A mammory parameter set in authoring form: volume × garment
/// condition, side, the adult gate, tuning, and the drive
/// inputs (9-vector thorax drive frames plus arm-swing values).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthoringParams {
    /// Single-side volume in mL (one of the model's volumes).
    pub volume_ml: f64,
    /// Garment condition name (`none|bra|sports|bikini`).
    pub condition: String,
    /// Side (`"L"` or `"R"`).
    pub side: String,
    /// The adult attestation; construction refuses without it.
    pub adult: bool,
    /// Softness multiplier (model range 1.0..=2.0).
    pub softness: f64,
    /// Damping multiplier (model range 0.25..=1.0).
    pub damping: f64,
    /// Thorax drive frames (9-vectors), in playback order.
    #[serde(default)]
    pub drive: Vec<[f64; 9]>,
    /// Arm-swing value per drive frame.
    #[serde(default)]
    pub arm: Vec<f64>,
}

impl AuthoringParams {
    /// The parameters of a constructed model, with no drive
    /// inputs attached.
    pub fn of_model(model: &SwayModel) -> Self {
        Self {
            volume_ml: model.volume_ml(),
            condition: model.condition().as_str().to_owned(),
            side: model.side().as_str().to_owned(),
            adult: true,
            softness: model.softness(),
            damping: model.damping(),
            drive: Vec::new(),
            arm: Vec::new(),
        }
    }

    /// Constructs the sway model these parameters describe.
    /// The adult gate and all range rules are the model's own.
    pub fn build_model(&self) -> Result<SwayModel, SwayError> {
        SwayModel::new(
            self.volume_ml,
            Condition::parse(&self.condition)?,
            self.adult,
            BreastSide::parse(&self.side)?,
            self.softness,
            self.damping,
        )
    }

    /// This parameter set as a JSON object (the form carried in
    /// the authoring document).
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).expect("authoring params always serialize")
    }

    /// Parses a parameter set from its JSON object form.
    pub fn from_value(value: &Value) -> Result<Self, SwayError> {
        serde_json::from_value(value.clone())
            .map_err(|e| SwayError::InvalidArgument(format!("mammory authoring params: {e}")))
    }
}

/// Wraps a parameter set in an ardor authoring document
/// (scene-3d/1 authoring form: `{format, id, title,
/// active_camera, nodes}`), with the parameters carried in the
/// character node's block — the form ardor's validator admits
/// (its per-kind block check requires the block's named string
/// field and does not deny further fields in the block).
pub fn ardor_authoring_document(id: &str, title: &str, params: &AuthoringParams) -> Value {
    json!({
        "format": ARDOR_SCENE_FORMAT,
        "id": id,
        "title": title,
        "active_camera": "main-camera",
        "nodes": [
            {"id": "stage-root", "kind": "anchor", "parent": null,
             "anchor": {"role": "stage"}},
            {"id": "main-camera", "kind": "camera", "parent": null,
             "transform": {"position": [0.0, 1.6, 4.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]},
             "camera": {"fov_deg": 50.0, "near_m": 0.1, "far_m": 100.0}},
            {"id": "hero", "kind": "character", "parent": null,
             "character": {"character": "hero", "mammory": params.to_value()}},
        ],
    })
}

/// Extracts the mammory parameter set from an ardor authoring
/// document and constructs the model. Returns the model and
/// the parameter set as read.
pub fn mammory_from_ardor_document(doc: &Value) -> Result<(SwayModel, AuthoringParams), SwayError> {
    if doc.get("format").and_then(Value::as_str) != Some(ARDOR_SCENE_FORMAT) {
        return Err(SwayError::InvalidArgument(format!(
            "ardor authoring document format must be {ARDOR_SCENE_FORMAT}"
        )));
    }
    let nodes = doc.get("nodes").and_then(Value::as_array).ok_or_else(|| {
        SwayError::InvalidArgument("ardor authoring document requires a 'nodes' array".to_owned())
    })?;
    for node in nodes {
        if node.get("kind").and_then(Value::as_str) == Some("character")
            && let Some(block) = node.get("character")
            && let Some(params_value) = block.get("mammory")
        {
            let params = AuthoringParams::from_value(params_value)?;
            let model = params.build_model()?;
            return Ok((model, params));
        }
    }
    Err(SwayError::InvalidArgument(
        "ardor authoring document carries no character node with a mammory parameter set"
            .to_owned(),
    ))
}

// ---------------------------------------------------------------------------
// ache pattern shape (ache.pattern/v1)
// ---------------------------------------------------------------------------

/// The pattern document format ache loads.
pub const ACHE_PATTERN_FORMAT: &str = "ache.pattern/v1";
/// Ache's pattern total-duration bound (30 minutes).
pub const ACHE_PATTERN_DURATION_MS_MAX: u64 = 30 * 60 * 1000;
/// Displacement scale (m) at which sway motion maps to full
/// intensity: the model's per-point bound.
pub const ACHE_DISPLACEMENT_SCALE_M: f64 = SWAY_AMPLITUDE_CAP_M;
/// Velocity contribution scale: velocity counts as the
/// displacement it produces over this interval (s).
pub const ACHE_VELOCITY_SCALE_SEC: f64 = 0.05;

/// One frame of mammory motion state: per-point displacements
/// and velocities (m, m/s) in the model's 19-point layout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionFrame {
    /// Per-point displacement (m).
    pub displacements: Coords19,
    /// Per-point velocity (m/s).
    pub velocities: Coords19,
}

/// Turns a sequence of step outputs into motion frames:
/// velocities are the finite difference of successive
/// displacements; the first frame's velocity is zero.
#[derive(Clone, Debug, Default)]
pub struct MotionTracker {
    last: Option<Coords19>,
}

impl MotionTracker {
    /// Creates an empty tracker.
    pub fn new() -> Self {
        Self { last: None }
    }

    /// Feeds one step output (`dt` = the step's interval) and
    /// returns the motion frame.
    pub fn push(&mut self, dt: f64, displacements: Coords19) -> MotionFrame {
        let velocities = match self.last {
            Some(prev) if dt > 0.0 => std::array::from_fn(|i| {
                std::array::from_fn(|j| (displacements[i][j] - prev[i][j]) / dt)
            }),
            _ => [[0.0; 3]; 19],
        };
        self.last = Some(displacements);
        MotionFrame {
            displacements,
            velocities,
        }
    }
}

fn motion_magnitude(frame: &MotionFrame, region: usize) -> f64 {
    let d = frame.displacements[region];
    let v = frame.velocities[region];
    let mut sum = 0.0;
    for j in 0..3 {
        let combined = d[j] + ACHE_VELOCITY_SCALE_SEC * v[j];
        sum += combined * combined;
    }
    (sum.sqrt() / ACHE_DISPLACEMENT_SCALE_M).clamp(0.0, 1.0)
}

fn ache_intensity(frame: &MotionFrame, region: usize, ceiling: u8) -> u8 {
    (motion_magnitude(frame, region) * f64::from(ceiling)).round() as u8
}

fn valid_ache_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

/// Converts motion frames for one surface region into an
/// `ache.pattern/v1` document (function `Sway`): one linear
/// block per frame interval, intensities scaled into
/// `0..=ceiling`.
///
/// Ache's rules are honoured at this seam: the ceiling is a
/// caller-supplied bound in the pattern's 0..=100 scale — a
/// ceiling above 100 is refused (ache refuses over-ceiling
/// commands rather than clamping them, and this converter
/// never emits an intensity above the stated ceiling); the
/// total duration stays within ache's 30-minute pattern
/// bound. The output is a pattern document (data); it causes
/// no output by itself and passes under ache's own gate at
/// load/run time, unchanged.
pub fn ache_pattern_document(
    id: &str,
    frames: &[MotionFrame],
    region: usize,
    ceiling: u8,
    frame_ms: u64,
) -> Result<Value, SwayError> {
    if !valid_ache_id(id) {
        return Err(SwayError::InvalidArgument(format!(
            "ache pattern id {id:?} must be 1..=64 bytes of letters, digits, `_`, `-`, `.`"
        )));
    }
    if ceiling > 100 {
        return Err(SwayError::InvalidArgument(format!(
            "ache ceiling {ceiling} is above the pattern scale 0..=100; refused, not clamped"
        )));
    }
    if region >= POINTS.len() {
        return Err(SwayError::InvalidArgument(format!(
            "region index {region} outside the 19 surface points"
        )));
    }
    if frames.is_empty() {
        return Err(SwayError::InvalidArgument(
            "ache pattern needs at least one motion frame".to_owned(),
        ));
    }
    if frame_ms == 0 {
        return Err(SwayError::InvalidArgument(
            "ache pattern frame_ms must be at least 1".to_owned(),
        ));
    }
    let total_ms = (frames.len() as u64).saturating_mul(frame_ms);
    if total_ms > ACHE_PATTERN_DURATION_MS_MAX {
        return Err(SwayError::InvalidArgument(format!(
            "ache pattern total duration {total_ms} ms exceeds the bound of {ACHE_PATTERN_DURATION_MS_MAX} ms"
        )));
    }
    let mut blocks = Vec::with_capacity(frames.len());
    if frames.len() == 1 {
        blocks.push(json!({
            "kind": "square",
            "top": ache_intensity(&frames[0], region, ceiling),
            "bottom": ache_intensity(&frames[0], region, ceiling),
            "duration_ms": frame_ms,
        }));
    } else {
        for pair in frames.windows(2) {
            blocks.push(json!({
                "kind": "linear",
                "top": ache_intensity(&pair[1], region, ceiling),
                "bottom": ache_intensity(&pair[0], region, ceiling),
                "duration_ms": frame_ms,
            }));
        }
    }
    Ok(json!({
        "format": ACHE_PATTERN_FORMAT,
        "id": id,
        "function": "Sway",
        "sections": [{"blocks": blocks}],
        "loop": "once",
    }))
}

/// Converts motion frames into one `ache.pattern/v1`
/// document per surface region (19 documents), with ids
/// `<id_prefix>-<point name, lowercase>`.
pub fn ache_pattern_documents(
    id_prefix: &str,
    frames: &[MotionFrame],
    ceiling: u8,
    frame_ms: u64,
) -> Result<Vec<Value>, SwayError> {
    let mut out = Vec::with_capacity(POINTS.len());
    for (region, name) in POINTS.iter().enumerate() {
        let id = format!("{id_prefix}-{}", name.to_lowercase());
        out.push(ache_pattern_document(
            &id, frames, region, ceiling, frame_ms,
        )?);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// smoulder take shape (mammory-take/1, mirroring torogao-take/1)
// ---------------------------------------------------------------------------

/// Take-shaped document format for mammory runs. Mirrors the
/// `torogao-take/1` envelope (model, model digest, frame
/// count, payload, document hash) and its hash discipline.
pub const MAMMORY_TAKE_FORMAT: &str = "mammory-take/1";

/// One recorded frame of a take: per-point displacements and
/// world positions (m).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TakeFrame {
    /// Per-point displacement (m).
    pub disp: Coords19,
    /// Per-point world position (m).
    pub pos: Coords19,
}

/// A take-shaped mammory document: the envelope fields and
/// hash discipline of `torogao-take/1`, with the sway run as
/// the payload.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MammoryTake {
    /// Format stamp; must equal [`MAMMORY_TAKE_FORMAT`].
    pub format: String,
    /// Model identifier (the producing model, by name).
    pub model: String,
    /// SHA-256 (lowercase hex) of the model artefact of record.
    pub model_sha256: String,
    /// Frame count; must equal `take_frames.len()`.
    pub frames: u64,
    /// Single-side volume in mL.
    pub volume_ml: f64,
    /// Garment condition name.
    pub condition: String,
    /// Side (`"L"` or `"R"`).
    pub side: String,
    /// Softness multiplier.
    pub softness: f64,
    /// Damping multiplier.
    pub damping: f64,
    /// The recorded frames.
    pub take_frames: Vec<TakeFrame>,
    /// SHA-256 (lowercase hex) of the canonical serialization
    /// of this document with this field emptied.
    pub take_sha256: String,
}

impl MammoryTake {
    /// Builds a take document and stamps its hash.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        model: &str,
        model_sha256: &str,
        volume_ml: f64,
        condition: &str,
        side: &str,
        softness: f64,
        damping: f64,
        take_frames: Vec<TakeFrame>,
    ) -> Self {
        let mut take = Self {
            format: MAMMORY_TAKE_FORMAT.to_owned(),
            model: model.to_owned(),
            model_sha256: model_sha256.to_owned(),
            frames: take_frames.len() as u64,
            volume_ml,
            condition: condition.to_owned(),
            side: side.to_owned(),
            softness,
            damping,
            take_frames,
            take_sha256: String::new(),
        };
        take.take_sha256 = take.compute_hash();
        take
    }

    /// Canonical bytes under the hash discipline: the
    /// serialization of this document with `take_sha256`
    /// emptied.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut emptied = self.clone();
        emptied.take_sha256 = String::new();
        serde_json::to_vec(&emptied).expect("a typed take always serializes")
    }

    fn compute_hash(&self) -> String {
        let digest = Sha256::digest(self.canonical_bytes());
        digest.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Validates the format stamp, the frame count, and the
    /// document hash.
    pub fn validate(&self) -> Result<(), SwayError> {
        if self.format != MAMMORY_TAKE_FORMAT {
            return Err(SwayError::InvalidArgument(format!(
                "take format {:?} must be {MAMMORY_TAKE_FORMAT:?}",
                self.format
            )));
        }
        if self.frames != self.take_frames.len() as u64 {
            return Err(SwayError::InvalidArgument(format!(
                "take frames {} disagrees with the recorded {} frames",
                self.frames,
                self.take_frames.len()
            )));
        }
        if self.take_sha256 != self.compute_hash() {
            return Err(SwayError::InvalidArgument(
                "take hash mismatch: the document was altered after stamping".to_owned(),
            ));
        }
        Ok(())
    }

    /// Parses and validates a take document from JSON bytes.
    pub fn parse_document(bytes: &[u8]) -> Result<Self, SwayError> {
        let take: Self = serde_json::from_slice(bytes)
            .map_err(|e| SwayError::InvalidArgument(format!("take parse: {e}")))?;
        take.validate()?;
        Ok(take)
    }
}

/// Records a take by stepping `model` over `drives`/`arms` at
/// `dt` and capturing every frame.
pub fn record_take(
    model: &mut SwayModel,
    model_id: &str,
    model_sha256: &str,
    dt: f64,
    drives: &[[f64; 9]],
    arms: &[f64],
) -> Result<MammoryTake, SwayError> {
    let mut frames = Vec::with_capacity(drives.len());
    for (drive, arm) in drives.iter().zip(arms.iter()) {
        let (disp, pos) = model.step_coords(dt, *drive, *arm)?;
        frames.push(TakeFrame { disp, pos });
    }
    Ok(MammoryTake::build(
        model_id,
        model_sha256,
        model.volume_ml(),
        model.condition().as_str(),
        model.side().as_str(),
        model.softness(),
        model.damping(),
        frames,
    ))
}
