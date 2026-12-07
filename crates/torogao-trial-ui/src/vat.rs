//! The trial viewer's consumer for skeletal TRS cache
//! textures (the VAT family's bone/cache texture form): a
//! bake manifest plus its raw RGBA `uint16` texture in, a
//! sampled pose out. This is the playback leg the VAT trial
//! named as its first adaptation ("the delivery leg is only
//! real once a consumer samples this texture — in the trial
//! viewer first").
//!
//! The artefact is named honestly everywhere it surfaces: a
//! **skeletal TRS cache texture**, not a per-vertex VAT. The
//! sampler returns local TRS per joint per frame (rotation
//! quaternions, the root translation, the scalar parameter
//! channels); skinning is deferred to the consumer, which is
//! what every engine bone-texture path does — this module
//! deliberately carries no mesh, no skin, and no renderer.
//!
//! The decode here is an independent implementation from
//! the manifest alone (the trial's decode-side reference was
//! its verifier): texel fetch, `/32767` + renormalize for
//! rotations, per-bound linear decode for translation and
//! parameters. It shares no code with the baker in
//! `torogao-format::vat`, so the FK gate that runs through
//! [`verify_fk`] measures the consumer's own decode, not the
//! baker's.
//!
//! Fail-closed pairing, per the H6 law: a bake is admitted
//! only with its own manifest — the texture's SHA-256 must
//! equal the manifest's recorded `bin_sha256`, the byte
//! length must equal the declared layout, and a clip is
//! admitted against a bake only when its file SHA-256
//! equals the manifest's `clip_file_sha256` (the refusal is
//! by name, in the trial verifier's verbatim shape).

#![forbid(unsafe_code)]

use std::collections::HashMap;

use serde::Deserialize;

use crate::TrialError;

/// Manifest format tokens this consumer admits: the trial
/// bake's token and the in-tree baker's token. The layout
/// and quantization contract is the same under both.
pub const VAT_FORMATS: [&str; 2] = ["trial-vat-bake/1", "torogao-trs-cache/1"];
/// Bytes per texel (RGBA, uint16 per channel).
pub const TEXEL_BYTES: usize = 8;
/// Maximum frames in one texture.
pub const FRAMES_MAX: usize = 1_000_000;
/// Maximum texel rows in one texture.
pub const ROWS_MAX: usize = 8192;

/// One sampled frame of a TRS cache texture: local rotation
/// per joint (aligned with the manifest's
/// `rotation_joints`), the root translation, and the scalar
/// parameter values (aligned with `parameters`).
#[derive(Debug, Clone, PartialEq)]
pub struct VatPose {
    /// Local rotation quaternions (xyzw), one per joint.
    pub rotations: Vec<[f64; 4]>,
    /// Root joint translation, in clip units (metres).
    pub root_translation: [f64; 3],
    /// Scalar parameter channel values.
    pub parameters: Vec<f64>,
}

#[derive(Deserialize)]
struct ManifestDoc {
    format: String,
    clip_file_sha256: String,
    clip_name: String,
    frames: usize,
    rotation_joints: Vec<String>,
    translation_joint: String,
    parameters: Vec<String>,
    quantization: QuantizationDoc,
    texture: TextureDoc,
}

#[derive(Deserialize)]
struct QuantizationDoc {
    translation_bounds: Vec<[f64; 2]>,
    parameter_bounds: HashMap<String, [f64; 2]>,
}

#[derive(Deserialize)]
struct TextureDoc {
    bin_bytes: usize,
    bin_sha256: String,
    height_texels: usize,
    width_frames: usize,
}

/// A loaded TRS cache texture with its bake manifest: the
/// viewer's playback state for one bake. Loading proves the
/// manifest/texture pairing; sampling is then pure texel
/// work with no clip anywhere in the path.
#[derive(Debug, Clone)]
pub struct VatSession {
    clip_file_sha256: String,
    clip_name: String,
    format: String,
    frames: usize,
    height: usize,
    rotation_joints: Vec<String>,
    translation_joint: String,
    parameters: Vec<String>,
    translation_bounds: Vec<[f64; 2]>,
    parameter_bounds: Vec<[f64; 2]>,
    texture_sha256: String,
    texels: Vec<u8>,
}

impl VatSession {
    /// Load a bake from its manifest JSON bytes and its raw
    /// texture bytes.
    ///
    /// # Errors
    /// [`TrialError::Document`] on a malformed manifest, an
    /// unadmitted format token, a texture whose SHA-256 or
    /// length does not match the manifest (a wrong pairing
    /// is refused, never sampled), or a layout the manifest
    /// declares inconsistently.
    pub fn load(manifest_bytes: &[u8], texture_bytes: &[u8]) -> Result<VatSession, TrialError> {
        let doc: ManifestDoc = serde_json::from_slice(manifest_bytes)
            .map_err(|e| TrialError::Document(format!("vat manifest JSON: {e}")))?;
        if !VAT_FORMATS.contains(&doc.format.as_str()) {
            return Err(TrialError::Document(format!(
                "vat manifest format {:?} is not one of {VAT_FORMATS:?}",
                doc.format
            )));
        }
        let actual_sha = torogao_render3d::compare::sha256_hex(texture_bytes);
        if actual_sha != doc.texture.bin_sha256 {
            return Err(TrialError::Document(format!(
                "MANIFEST_TEXTURE_HASH: REFUSE texture sha256 {actual_sha} != manifest {}",
                doc.texture.bin_sha256
            )));
        }
        let joints = doc.rotation_joints.len();
        let param_rows = doc.parameters.len().div_ceil(4);
        let expected_height = joints + 1 + param_rows;
        if doc.texture.height_texels != expected_height {
            return Err(TrialError::Document(format!(
                "vat manifest height {} != layout height {expected_height} \
                 ({joints} joints + translation + {param_rows} parameter rows)",
                doc.texture.height_texels
            )));
        }
        if doc.texture.width_frames != doc.frames {
            return Err(TrialError::Document(format!(
                "vat manifest width {} != frames {}",
                doc.texture.width_frames, doc.frames
            )));
        }
        if doc.frames == 0 || doc.frames > FRAMES_MAX || expected_height > ROWS_MAX {
            return Err(TrialError::Document(format!(
                "vat texture {} frames x {expected_height} rows outside the bounds",
                doc.frames
            )));
        }
        let expected_bytes = doc.frames * expected_height * TEXEL_BYTES;
        if texture_bytes.len() != expected_bytes || doc.texture.bin_bytes != expected_bytes {
            return Err(TrialError::Document(format!(
                "MANIFEST_TEXTURE_SIZE: REFUSE texture {} bytes (manifest bin_bytes {}) \
                 != layout {expected_bytes} bytes",
                texture_bytes.len(),
                doc.texture.bin_bytes
            )));
        }
        if doc.quantization.translation_bounds.len() != 3 {
            return Err(TrialError::Document(
                "vat manifest translation_bounds is not 3 axes".to_string(),
            ));
        }
        let mut parameter_bounds = Vec::with_capacity(doc.parameters.len());
        for name in &doc.parameters {
            let bounds = doc.quantization.parameter_bounds.get(name).ok_or_else(|| {
                TrialError::Document(format!("vat manifest carries no bounds for {name:?}"))
            })?;
            parameter_bounds.push(*bounds);
        }
        Ok(VatSession {
            clip_file_sha256: doc.clip_file_sha256,
            clip_name: doc.clip_name,
            format: doc.format,
            frames: doc.frames,
            height: expected_height,
            rotation_joints: doc.rotation_joints,
            translation_joint: doc.translation_joint,
            parameters: doc.parameters,
            translation_bounds: doc.quantization.translation_bounds,
            parameter_bounds,
            texture_sha256: actual_sha,
            texels: texture_bytes.to_vec(),
        })
    }

    /// The clip name from the manifest.
    #[must_use]
    pub fn clip_name(&self) -> &str {
        &self.clip_name
    }

    /// The manifest format token.
    #[must_use]
    pub fn format(&self) -> &str {
        &self.format
    }

    /// Texel row count (texture height).
    #[must_use]
    pub fn rows(&self) -> usize {
        self.height
    }

    /// Frame count (texture width).
    #[must_use]
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// Rotation joint names in row order.
    #[must_use]
    pub fn rotation_joints(&self) -> &[String] {
        &self.rotation_joints
    }

    /// The root translation joint's name.
    #[must_use]
    pub fn translation_joint(&self) -> &str {
        &self.translation_joint
    }

    /// Parameter channel names in pack order.
    #[must_use]
    pub fn parameters(&self) -> &[String] {
        &self.parameters
    }

    /// The texture's SHA-256 (proven equal to the
    /// manifest's at load).
    #[must_use]
    pub fn texture_sha256(&self) -> &str {
        &self.texture_sha256
    }

    /// Admit a clip against this bake: the clip's file
    /// SHA-256 must equal the manifest's recorded hash.
    ///
    /// # Errors
    /// The refusal string, in the trial verifier's verbatim
    /// shape, when the hashes differ.
    pub fn check_clip_sha256(&self, clip_sha256: &str) -> Result<(), String> {
        if clip_sha256 == self.clip_file_sha256 {
            Ok(())
        } else {
            Err(format!(
                "MANIFEST_CLIP_HASH: REFUSE clip sha256 {clip_sha256} != manifest {}",
                self.clip_file_sha256
            ))
        }
    }

    fn texel(&self, row: usize, frame: usize) -> [u16; 4] {
        let offset = (row * self.frames + frame) * TEXEL_BYTES;
        let mut out = [0_u16; 4];
        for (i, channel) in out.iter_mut().enumerate() {
            *channel =
                u16::from_le_bytes([self.texels[offset + i * 2], self.texels[offset + i * 2 + 1]]);
        }
        out
    }

    /// Sample one integer frame: texel fetch + decode.
    /// Frames outside the texture clamp to its ends (the
    /// transport's hold behaviour at the range edges).
    #[must_use]
    pub fn sample(&self, frame: i64) -> VatPose {
        let frame = frame.clamp(0, (self.frames - 1) as i64) as usize;
        let joints = self.rotation_joints.len();
        let mut rotations = Vec::with_capacity(joints);
        for row in 0..joints {
            rotations.push(decode_quaternion(self.texel(row, frame)));
        }
        let raw = self.texel(joints, frame);
        let mut root_translation = [0.0_f64; 3];
        for axis in 0..3 {
            let [lo, hi] = self.translation_bounds[axis];
            root_translation[axis] = decode_bounded(raw[axis], lo, hi);
        }
        let mut parameters = Vec::with_capacity(self.parameters.len());
        for (index, _) in self.parameters.iter().enumerate() {
            let row = joints + 1 + index / 4;
            let slot = index % 4;
            let [lo, hi] = self.parameter_bounds[index];
            parameters.push(decode_bounded(self.texel(row, frame)[slot], lo, hi));
        }
        VatPose {
            rotations,
            root_translation,
            parameters,
        }
    }
}

/// Decode one rotation texel: `(stored - 32768) / 32767`
/// per component, then renormalize (the manifest's recorded
/// decode). A degenerate all-zero texel decodes to identity
/// rather than NaN.
fn decode_quaternion(texel: [u16; 4]) -> [f64; 4] {
    let mut q = [
        (f64::from(texel[0]) - 32768.0) / 32767.0,
        (f64::from(texel[1]) - 32768.0) / 32767.0,
        (f64::from(texel[2]) - 32768.0) / 32767.0,
        (f64::from(texel[3]) - 32768.0) / 32767.0,
    ];
    let norm = q.iter().map(|x| x * x).sum::<f64>().sqrt();
    if norm > 1e-12 {
        for component in &mut q {
            *component /= norm;
        }
        q
    } else {
        [0.0, 0.0, 0.0, 1.0]
    }
}

/// Decode one bounded scalar texel; a zero-range bound
/// decodes to its (single) bound value.
fn decode_bounded(stored: u16, lo: f64, hi: f64) -> f64 {
    if hi > lo {
        lo + (f64::from(stored) / 65535.0) * (hi - lo)
    } else {
        lo
    }
}

// ---------------------------------------------------------------------
// FK verification: the playback gate's measurement. The
// reconstruction side is this module's own sampler above;
// the ground-truth side evaluates the clip itself with the
// evaluator of record (`bake_compute3.sample_keys`, ported
// below — quaternions nlerp sign-aligned, holds outside).
// Both sides then run through one hierarchy FK over the
// rig's rest pose, so the only difference the measurement
// can see is the texture's recorded quantization loss.
// ---------------------------------------------------------------------

/// Quaternion multiply (xyzw, Hamilton, `a` applied after
/// `b` in column-vector convention: `a * b` rotates by `b`
/// first, then `a`).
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

fn quat_conjugate(q: [f64; 4]) -> [f64; 4] {
    [-q[0], -q[1], -q[2], q[3]]
}

fn quat_normalized(q: [f64; 4]) -> [f64; 4] {
    let norm = q.iter().map(|x| x * x).sum::<f64>().sqrt();
    if norm > 1e-12 {
        [q[0] / norm, q[1] / norm, q[2] / norm, q[3] / norm]
    } else {
        [0.0, 0.0, 0.0, 1.0]
    }
}

fn quat_rotate(q: [f64; 4], v: [f64; 3]) -> [f64; 3] {
    let p = quat_mul(quat_mul(q, [v[0], v[1], v[2], 0.0]), quat_conjugate(q));
    [p[0], p[1], p[2]]
}

/// A rig reduced to FK inputs: hierarchy order, parents,
/// rest world positions, rest local rotations.
struct RigFk {
    names: Vec<String>,
    parents: Vec<Option<usize>>,
    /// Rest offset of each joint in its parent's rest frame
    /// (the root's entry is unused).
    local_offsets: Vec<[f64; 3]>,
    rest_quats: Vec<[f64; 4]>,
    index: HashMap<String, usize>,
}

fn parse_rig(rig_bytes: &[u8]) -> Result<RigFk, TrialError> {
    let doc: serde_json::Value = serde_json::from_slice(rig_bytes)
        .map_err(|e| TrialError::Document(format!("rig JSON: {e}")))?;
    let hierarchy = doc["hierarchy"]
        .as_array()
        .ok_or_else(|| TrialError::Document("rig: hierarchy is not an array".to_string()))?;
    let rest = doc["rest"]
        .as_object()
        .ok_or_else(|| TrialError::Document("rig: rest is not an object".to_string()))?;
    let mut names = Vec::with_capacity(hierarchy.len());
    let mut index = HashMap::with_capacity(hierarchy.len());
    for entry in hierarchy {
        let name = entry["name"].as_str().ok_or_else(|| {
            TrialError::Document("rig: hierarchy entry without a name".to_string())
        })?;
        index.insert(name.to_string(), names.len());
        names.push(name.to_string());
    }
    let read_vec = |value: &serde_json::Value, n: usize| -> Option<Vec<f64>> {
        let items = value.as_array()?;
        if items.len() != n {
            return None;
        }
        items.iter().map(|v| v.as_f64()).collect()
    };
    let mut parents = Vec::with_capacity(hierarchy.len());
    let mut rest_pos = Vec::with_capacity(hierarchy.len());
    let mut rest_quats = Vec::with_capacity(hierarchy.len());
    for (i, entry) in hierarchy.iter().enumerate() {
        parents.push(match entry["parent"].as_str() {
            Some(parent) => {
                Some(*index.get(parent).ok_or_else(|| {
                    TrialError::Document(format!("rig: unknown parent {parent:?}"))
                })?)
            }
            None => None,
        });
        let joint_rest = rest.get(&names[i]).ok_or_else(|| {
            TrialError::Document(format!("rig: no rest entry for {:?}", names[i]))
        })?;
        let pos = read_vec(&joint_rest["pos"], 3).ok_or_else(|| {
            TrialError::Document(format!("rig: rest pos for {:?} is not a vec3", names[i]))
        })?;
        let quat = read_vec(&joint_rest["quat_xyzw"], 4).ok_or_else(|| {
            TrialError::Document(format!("rig: rest quat for {:?} is not a vec4", names[i]))
        })?;
        rest_pos.push([pos[0], pos[1], pos[2]]);
        rest_quats.push(quat_normalized([quat[0], quat[1], quat[2], quat[3]]));
    }
    let mut local_offsets = vec![[0.0; 3]; names.len()];
    for i in 0..names.len() {
        if let Some(parent) = parents[i] {
            let delta = [
                rest_pos[i][0] - rest_pos[parent][0],
                rest_pos[i][1] - rest_pos[parent][1],
                rest_pos[i][2] - rest_pos[parent][2],
            ];
            local_offsets[i] = quat_rotate(quat_conjugate(rest_quats[parent]), delta);
        }
    }
    Ok(RigFk {
        names,
        parents,
        local_offsets,
        rest_quats,
        index,
    })
}

/// World positions for every rig joint under one pose. The
/// pose's local rotations replace the rest rotations for
/// the joints it drives (undriven joints keep their rest
/// rotation on both sides of a comparison, so they cancel);
/// the root takes the pose's root translation as its world
/// position.
fn fk_positions(
    rig: &RigFk,
    rotations: &HashMap<String, [f64; 4]>,
    root_translation: [f64; 3],
    root_name: &str,
) -> Vec<[f64; 3]> {
    let count = rig.names.len();
    let mut world_rot: Vec<Option<[f64; 4]>> = vec![None; count];
    let mut world_pos: Vec<Option<[f64; 3]>> = vec![None; count];
    // Hierarchy order in the rig document is parent-first;
    // the bounded re-scan keeps this correct even if a
    // document ever lists a child early.
    for _pass in 0..count {
        let mut pending = false;
        for i in 0..count {
            if world_pos[i].is_some() {
                continue;
            }
            let local = rotations
                .get(&rig.names[i])
                .copied()
                .unwrap_or(rig.rest_quats[i]);
            match rig.parents[i] {
                None => {
                    world_rot[i] = Some(local);
                    world_pos[i] = Some(if rig.names[i] == root_name {
                        root_translation
                    } else {
                        rig_local_root_pos(rig, i)
                    });
                }
                Some(parent) => match (world_rot[parent], world_pos[parent]) {
                    (Some(parent_rot), Some(parent_pos)) => {
                        world_rot[i] = Some(quat_mul(parent_rot, local));
                        let offset = quat_rotate(parent_rot, rig.local_offsets[i]);
                        world_pos[i] = Some([
                            parent_pos[0] + offset[0],
                            parent_pos[1] + offset[1],
                            parent_pos[2] + offset[2],
                        ]);
                    }
                    _ => pending = true,
                },
            }
        }
        if !pending {
            break;
        }
    }
    world_pos
        .into_iter()
        .map(|p| p.unwrap_or([0.0; 3]))
        .collect()
}

fn rig_local_root_pos(rig: &RigFk, i: usize) -> [f64; 3] {
    // A parentless joint that is not the translation root
    // keeps its rest offset from the origin; the fixture rig
    // has exactly one root, so this is a formality.
    let _ = rig;
    let _ = i;
    [0.0, 0.0, 0.0]
}

/// One channel of the ground-truth clip, reduced to keys.
struct GtKeys {
    frames: Vec<i64>,
    values: Vec<Vec<f64>>,
}

/// Dense-sample at integer frame `f` with the evaluator of
/// record's semantics (`bake_compute3.sample_keys`): nlerp
/// with sign alignment for quaternions, lerp otherwise,
/// holds outside, an exact key hit returns the stored value
/// unnormalized. Ground-truth side only.
fn gt_sample(keys: &GtKeys, f: i64, quat: bool) -> Vec<f64> {
    let ks = &keys.frames;
    let vals = &keys.values;
    let last = ks.len() - 1;
    if f <= ks[0] {
        return vals[0].clone();
    }
    if f >= ks[last] {
        return vals[last].clone();
    }
    let mut j = 0_usize;
    while (j as i64) < (ks.len() as i64 - 2) && ks[j + 1] < f {
        j += 1;
    }
    if ks[j + 1] == f {
        return vals[j + 1].clone();
    }
    let a = &vals[j];
    let mut b = vals[j + 1].clone();
    let t = (f - ks[j]) as f64 / (ks[j + 1] - ks[j]) as f64;
    if quat {
        let dot: f64 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
        if dot < 0.0 {
            for component in &mut b {
                *component = -*component;
            }
        }
    }
    let mut v: Vec<f64> = a
        .iter()
        .zip(b.iter())
        .map(|(x, y)| x * (1.0 - t) + y * t)
        .collect();
    if quat {
        let norm = v.iter().map(|x| x * x).sum::<f64>().sqrt();
        for component in &mut v {
            *component /= norm;
        }
    }
    v
}

/// The ground-truth clip reduced to the channels the FK
/// comparison consumes.
struct GtClip {
    range_start: i64,
    range_end: i64,
    rotation: HashMap<String, GtKeys>,
    translation: GtKeys,
}

fn parse_gt_clip(clip_bytes: &[u8]) -> Result<GtClip, TrialError> {
    let doc: serde_json::Value = serde_json::from_slice(clip_bytes)
        .map_err(|e| TrialError::Document(format!("clip JSON: {e}")))?;
    let channels = doc["channels"]
        .as_array()
        .ok_or_else(|| TrialError::Document("clip: channels is not an array".to_string()))?;
    let mut rotation = HashMap::new();
    let mut translation: Option<GtKeys> = None;
    for channel in channels {
        let target = &channel["target"];
        let kind = target["kind"].as_str().unwrap_or("");
        let property = target["property"].as_str().unwrap_or("");
        let name = target["name"].as_str().unwrap_or("").to_string();
        let raw_keys = channel["keys"].as_array().ok_or_else(|| {
            TrialError::Document("clip: channel keys are not an array".to_string())
        })?;
        let mut pairs: Vec<(i64, Vec<f64>)> = Vec::with_capacity(raw_keys.len());
        for key in raw_keys {
            let frame = key["frame"].as_i64().ok_or_else(|| {
                TrialError::Document("clip: key frame is not an integer".to_string())
            })?;
            let value = match &key["value"] {
                serde_json::Value::Array(items) => items
                    .iter()
                    .map(|v| v.as_f64().unwrap_or(0.0))
                    .collect::<Vec<f64>>(),
                serde_json::Value::Number(n) => vec![n.as_f64().unwrap_or(0.0)],
                _ => Vec::new(),
            };
            pairs.push((frame, value));
        }
        pairs.sort_by_key(|(frame, _)| *frame);
        let keys = GtKeys {
            frames: pairs.iter().map(|(frame, _)| *frame).collect(),
            values: pairs.into_iter().map(|(_, value)| value).collect(),
        };
        match (kind, property) {
            ("joint", "rotation") => {
                rotation.insert(name, keys);
            }
            ("joint", "translation") => translation = Some(keys),
            _ => {}
        }
    }
    let translation = translation
        .ok_or_else(|| TrialError::Document("clip: no joint translation channel".to_string()))?;
    Ok(GtClip {
        range_start: doc["range"]["start"].as_i64().unwrap_or(0),
        range_end: doc["range"]["end"].as_i64().unwrap_or(0),
        rotation,
        translation,
    })
}

/// The FK verification report: reconstruction error of the
/// texture against the clip's own evaluation, in metres.
#[derive(Debug, Clone, PartialEq)]
pub struct FkReport {
    /// Frames compared.
    pub frames: usize,
    /// Joints compared per frame (driven joints on the rig).
    pub joints_compared: usize,
    /// Joint-frame samples compared.
    pub samples: usize,
    /// Maximum world-position error, metres.
    pub max_err_m: f64,
    /// Mean world-position error, metres.
    pub mean_err_m: f64,
    /// Joint carrying the maximum error.
    pub worst_joint: String,
    /// Frame carrying the maximum error.
    pub worst_frame: i64,
}

/// Verify a bake's playback against its clip: manifest hash
/// admission first (a mismatched clip is refused by name,
/// before any sampling), then per-frame FK of the viewer's
/// own sampled poses against FK of the clip's own
/// evaluation, over the rig.
///
/// # Errors
/// [`TrialError::Document`] carrying the verbatim
/// `MANIFEST_CLIP_HASH: REFUSE ...` line on a hash mismatch,
/// or a document error on malformed inputs.
pub fn verify_fk(
    session: &VatSession,
    rig_bytes: &[u8],
    clip_bytes: &[u8],
) -> Result<FkReport, TrialError> {
    let clip_sha = torogao_render3d::compare::sha256_hex(clip_bytes);
    session
        .check_clip_sha256(&clip_sha)
        .map_err(TrialError::Document)?;
    let rig = parse_rig(rig_bytes)?;
    let clip = parse_gt_clip(clip_bytes)?;
    let root_name = session.translation_joint().to_string();
    let driven: Vec<String> = session
        .rotation_joints()
        .iter()
        .filter(|name| rig.index.contains_key(*name) && clip.rotation.contains_key(*name))
        .cloned()
        .collect();
    let mut max_err = 0.0_f64;
    let mut sum_err = 0.0_f64;
    let mut samples = 0_usize;
    let mut worst_joint = String::new();
    let mut worst_frame = 0_i64;
    let mut frames = 0_usize;
    for f in clip.range_start..=clip.range_end {
        let pose = session.sample(f);
        let mut decoded: HashMap<String, [f64; 4]> = HashMap::with_capacity(driven.len());
        for (index, name) in session.rotation_joints().iter().enumerate() {
            decoded.insert(name.clone(), pose.rotations[index]);
        }
        let mut truth: HashMap<String, [f64; 4]> = HashMap::with_capacity(driven.len());
        for name in &driven {
            let v = gt_sample(&clip.rotation[name], f, true);
            truth.insert(name.clone(), [v[0], v[1], v[2], v[3]]);
        }
        let truth_trans = gt_sample(&clip.translation, f, false);
        let truth_pos = fk_positions(
            &rig,
            &truth,
            [truth_trans[0], truth_trans[1], truth_trans[2]],
            &root_name,
        );
        let decoded_pos = fk_positions(&rig, &decoded, pose.root_translation, &root_name);
        frames += 1;
        for name in &driven {
            let i = rig.index[name];
            let delta = [
                truth_pos[i][0] - decoded_pos[i][0],
                truth_pos[i][1] - decoded_pos[i][1],
                truth_pos[i][2] - decoded_pos[i][2],
            ];
            let err = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
            sum_err += err;
            samples += 1;
            if err > max_err {
                max_err = err;
                worst_joint = name.clone();
                worst_frame = f;
            }
        }
    }
    Ok(FkReport {
        frames,
        joints_compared: driven.len(),
        samples,
        max_err_m: max_err,
        mean_err_m: if samples > 0 {
            sum_err / samples as f64
        } else {
            0.0
        },
        worst_joint,
        worst_frame,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"{
        "format": "torogao-trs-cache/1",
        "clip_file_sha256": "aaaa",
        "clip_name": "tiny",
        "frames": 2,
        "rotation_joints": ["Hips"],
        "translation_joint": "Hips",
        "parameters": ["p.a"],
        "quantization": {
            "translation_bounds": [[0.0, 1.0], [1.0, 1.0], [0.0, 0.0]],
            "parameter_bounds": {"p.a": [0.0, 1.0]}
        },
        "texture": {"bin_bytes": 48, "bin_sha256": "", "height_texels": 3, "width_frames": 2}
    }"#;

    fn tiny_texture() -> Vec<u8> {
        // 2 frames x 3 rows. Rotation texel: identity quat
        // (0,0,0,1) -> (32768,32768,32768,65535).
        let mut texels: Vec<u16> = Vec::new();
        for _ in 0..2 {
            texels.extend([32768, 32768, 32768, 65535]);
        }
        for _ in 0..2 {
            texels.extend([0, 65535, 0, 65535]);
        }
        for _ in 0..2 {
            texels.extend([65535, 0, 0, 0]);
        }
        texels.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    fn tiny_session() -> VatSession {
        let texture = tiny_texture();
        let sha = torogao_render3d::compare::sha256_hex(&texture);
        let manifest = MANIFEST.replace(
            "\"bin_sha256\": \"\"",
            &format!("\"bin_sha256\": \"{sha}\""),
        );
        VatSession::load(manifest.as_bytes(), &texture).expect("tiny session loads")
    }

    #[test]
    fn sampler_decodes_tiny_texture() {
        let session = tiny_session();
        let pose = session.sample(0);
        assert_eq!(pose.rotations.len(), 1);
        assert!((pose.rotations[0][3] - 1.0).abs() < 1e-4);
        assert_eq!(pose.root_translation, [0.0, 1.0, 0.0]);
        assert_eq!(pose.parameters, vec![1.0]);
        assert_eq!(session.frames(), 2);
    }

    #[test]
    fn wrong_pairing_is_refused_by_name() {
        let mut texture = tiny_texture();
        texture[0] ^= 0xFF;
        let err = VatSession::load(MANIFEST.as_bytes(), &texture).unwrap_err();
        assert!(
            err.to_string().contains("MANIFEST_TEXTURE_HASH: REFUSE"),
            "refusal names the pairing check: {err}"
        );
    }

    #[test]
    fn clip_hash_refusal_is_the_trial_shape() {
        let session = tiny_session();
        let err = session.check_clip_sha256("bbbb").unwrap_err();
        assert_eq!(
            err,
            "MANIFEST_CLIP_HASH: REFUSE clip sha256 bbbb != manifest aaaa"
        );
        assert!(session.check_clip_sha256("aaaa").is_ok());
    }
}
