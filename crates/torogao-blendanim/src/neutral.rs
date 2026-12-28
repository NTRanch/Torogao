//! The `torogao-blend-anim/1` neutral document: everything
//! the bench's converter reads from Blender's animation data
//! model, and nothing it does not.
//!
//! The bridge (`tools/blender/torogao_bench/bridge.py`) dumps
//! this document from a live Blender scene; it performs no
//! conversion semantics — it marshals state. All semantics
//! (curve evaluation, clip assembly, NLA evaluation) live in
//! this crate, where they are gated against Blender oracles.
//!
//! Field census, traced to `converter.py` / `nla_front.py` /
//! `h2_gate.py` reads:
//! - scene rate (`render.fps`, `render.fps_base`) and range;
//! - per action: the slotted-action walk (layers -> KEYFRAME
//!   strips -> per-slot channelbags) flattened to a curve
//!   list, each curve's `data_path`, `array_index`, modifier
//!   names, and its keyframe points in full (co, both handles
//!   and their types, interpolation, key type, easing mode and
//!   the easing parameters), plus the round-trip stash string
//!   and the asset mark;
//! - the armature's bone `matrix_local` rows and pose-bone
//!   rotation modes (the binding conversion and the euler
//!   route read exactly these);
//! - the body's shape-key names and its key action's name;
//! - the armature's animation stack: the active action's name
//!   and every NLA track/strip field the front copies or the
//!   evaluator consumes.

use serde::{Deserialize, Serialize};

pub const FORMAT: &str = "torogao-blend-anim/1";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneDoc {
    pub format: String,
    pub scene: SceneInfo,
    pub armature: Option<ArmatureDoc>,
    pub body: Option<BodyDoc>,
    pub actions: Vec<ActionDoc>,
    pub animation: Option<AnimationDoc>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneInfo {
    pub fps: i64,
    pub fps_base: f64,
    pub frame_start: i64,
    pub frame_end: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ArmatureDoc {
    /// The Blender object's name.
    pub object: String,
    pub bones: Vec<BoneDoc>,
    /// Pose-bone rotation modes, by bone name.
    pub pose_rotation_modes: Vec<(String, String)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BoneDoc {
    pub name: String,
    /// `bone.matrix_local`, row-major 4x4. The bridge dumps
    /// the matrix as four rows; a flat 16-vector (this
    /// crate's own serialisation) is also accepted.
    #[serde(deserialize_with = "de_matrix_local")]
    pub matrix_local: [f64; 16],
}

fn de_matrix_local<'de, D>(deserializer: D) -> Result<[f64; 16], D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    let array = value
        .as_array()
        .ok_or_else(|| serde::de::Error::custom("matrix_local must be an array"))?;
    let mut out = [0.0; 16];
    if array.len() == 16 {
        for (i, entry) in array.iter().enumerate() {
            out[i] = entry
                .as_f64()
                .ok_or_else(|| serde::de::Error::custom("matrix_local entry not a number"))?;
        }
        return Ok(out);
    }
    if array.len() == 4 {
        for (r, row) in array.iter().enumerate() {
            let row = row
                .as_array()
                .filter(|row| row.len() == 4)
                .ok_or_else(|| serde::de::Error::custom("matrix_local rows must be 4x4"))?;
            for (c, entry) in row.iter().enumerate() {
                out[r * 4 + c] = entry
                    .as_f64()
                    .ok_or_else(|| serde::de::Error::custom("matrix_local entry not a number"))?;
            }
        }
        return Ok(out);
    }
    Err(serde::de::Error::custom(
        "matrix_local must be 16 entries or 4 rows of 4",
    ))
}

impl BoneDoc {
    /// The 3x3 of `matrix_local` (rows), as the binding law
    /// consumes it.
    pub fn mat3(&self) -> [[f64; 3]; 3] {
        let m = &self.matrix_local;
        [[m[0], m[1], m[2]], [m[4], m[5], m[6]], [m[8], m[9], m[10]]]
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BodyDoc {
    /// The Blender object's name.
    pub object: String,
    /// The shape-key datablock's name (the KEY slot's name on
    /// import).
    pub key_block_name: String,
    /// Shape-key block names, in order (index 0 is the basis).
    pub shape_keys: Vec<String>,
    /// The shape keys' active action name, if any.
    pub key_action: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActionDoc {
    pub name: String,
    pub is_asset: bool,
    /// The `torogao_clip_stash` custom property verbatim.
    pub stash: Option<String>,
    pub fcurves: Vec<FCurveDoc>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FCurveDoc {
    pub data_path: String,
    pub array_index: i64,
    /// F-Curve modifier type names; the converter refuses a
    /// curve carrying any (it never read them).
    #[serde(default)]
    pub modifiers: Vec<String>,
    /// `CONSTANT` or `LINEAR` (the curve's extrapolation).
    #[serde(default = "default_extrapolation")]
    pub extrapolation: String,
    pub points: Vec<KeyPointDoc>,
}

fn default_extrapolation() -> String {
    "CONSTANT".to_string()
}

fn default_handle_type() -> String {
    "FREE".to_string()
}

fn default_key_type() -> String {
    "KEYFRAME".to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KeyPointDoc {
    pub co: [f64; 2],
    pub handle_left: [f64; 2],
    pub handle_right: [f64; 2],
    #[serde(default = "default_handle_type")]
    pub handle_left_type: String,
    #[serde(default = "default_handle_type")]
    pub handle_right_type: String,
    /// `CONSTANT` / `LINEAR` / `BEZIER` / an easing family
    /// (`SINE`, `QUAD`, ..., `ELASTIC`).
    pub interpolation: String,
    /// `KEYFRAME` / `BREAKDOWN` / `MOVING_HOLD` / `EXTREME` /
    /// `JITTER` / `GENERATED`.
    #[serde(default = "default_key_type")]
    pub key_type: String,
    /// `AUTO` / `EASE_IN` / `EASE_OUT` / `EASE_IN_OUT`.
    pub easing: String,
    pub back: f64,
    pub amplitude: f64,
    pub period: f64,
}

/// The armature's animation stack.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AnimationDoc {
    pub active_action: Option<String>,
    pub tracks: Vec<TrackDoc>,
    /// The shape keys' own NLA stack (the evaluated pose
    /// blends both stacks; morph channels live here).
    #[serde(default)]
    pub key_tracks: Vec<TrackDoc>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TrackDoc {
    pub name: String,
    pub mute: bool,
    pub solo: bool,
    pub lock: bool,
    pub strips: Vec<StripDoc>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StripDoc {
    pub name: String,
    /// Blender's strip type string (`ACTION` for the bench's
    /// strips).
    pub strip_type: String,
    pub action: Option<String>,
    pub frame_start: f64,
    pub frame_end: f64,
    pub action_frame_start: f64,
    pub action_frame_end: f64,
    /// `REPLACE` / `COMBINE` / `ADD` / `SUBTRACT` / `MUL`.
    pub blend_type: String,
    pub blend_in: f64,
    pub blend_out: f64,
    pub use_auto_blend: bool,
    pub influence: f64,
    pub use_animated_influence: bool,
    pub use_animated_time: bool,
    pub repeat: f64,
    pub scale: f64,
    pub strip_time: f64,
    pub use_reverse: bool,
    /// `NOTHING` / `HOLD` / `HOLD_FORWARD`.
    pub extrapolation: String,
    pub mute: bool,
}

/// Evaluated pose samples dumped by the bridge: the exact
/// reads `flatten_evaluated` and the H2 gate's pose sampling
/// perform, per frame.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SampleDoc {
    pub format: String,
    pub frames: Vec<FrameSample>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FrameSample {
    pub frame: i64,
    pub bones: Vec<BoneSample>,
    /// Shape-key values by block name (basis excluded).
    pub morphs: Vec<(String, f64)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BoneSample {
    pub name: String,
    /// `pose_bone.matrix_basis` quaternion, clip order
    /// [x, y, z, w] (the bridge converts from Blender's wxyz).
    pub basis_quat: [f64; 4],
    /// `pose_bone.matrix_basis` translation.
    pub basis_translation: [f64; 3],
    /// `pose_bone.rotation_quaternion`, clip order [x, y, z, w].
    pub prop_quat: [f64; 4],
    /// `pose_bone.location`.
    pub location: [f64; 3],
}

/// The clip -> action build document: everything the bridge
/// needs to construct Blender actions from a clip, with all
/// conversion decisions already made natively (per-point
/// coordinates, handles, interpolation, key types).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BuildDoc {
    pub format: String,
    pub actions: Vec<BuildAction>,
    /// The armature action is assigned to this object.
    pub armature_object: String,
    /// The key action is assigned to this shape-keys owner.
    pub body_object: Option<String>,
    /// Pose bones whose rotation mode the import sets to
    /// QUATERNION (the converter sets it for every bone it
    /// writes a rotation channel for).
    pub quaternion_bones: Vec<String>,
    /// Actions to mark as assets, as (action name,
    /// asset description) pairs (pose-asset import).
    pub mark_assets: Vec<(String, String)>,
}

pub const BUILD_FORMAT: &str = "torogao-blend-anim-build/1";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BuildAction {
    pub name: String,
    /// `OBJECT` or `KEY` (the slot's id type).
    pub id_type: String,
    pub slot_name: String,
    /// The stash string to set as `torogao_clip_stash`.
    pub stash: Option<String>,
    pub fcurves: Vec<BuildCurve>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BuildCurve {
    pub data_path: String,
    pub array_index: i64,
    pub group: String,
    pub points: Vec<BuildPoint>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BuildPoint {
    pub frame: f64,
    pub value: f64,
    /// `BEZIER` / `LINEAR` / `CONSTANT` (Blender names).
    pub interpolation: String,
    pub key_type: Option<String>,
    /// Explicit handle coordinates for BEZIER points.
    pub handle_left: Option<[f64; 2]>,
    pub handle_right: Option<[f64; 2]>,
}
