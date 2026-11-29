//! The curve-set types and the channel registries.
//!
//! Two registries, both closed sets — a name not in a registry is
//! not a channel, and the importer treats it as an error rather
//! than passing it through (see `import`):
//!
//! - `ARKIT_52`: the 52 canonical ARKit blendshape names. This is
//!   the interchange vocabulary of the whole bridge: A2F's
//!   blendshape output, the Blender face pack's shape keys, the
//!   VRM/Unity expression set and the UE plug-in all speak it or a
//!   mappable dialect of it.
//! - `BONE_CHANNELS`: the non-blendshape motion A2F also emits —
//!   jaw joint rotation, tongue translation, per-eye gaze — which
//!   rides bones, not shape keys, on rigs that have them.

use serde::{Deserialize, Serialize};

use crate::error::BridgeError;

pub const FORMAT_ID: &str = "torogao-facecurves/1";

/// The 52 canonical ARKit blendshape names, sorted byte-wise.
pub const ARKIT_52: [&str; 52] = [
    "browDownLeft",
    "browDownRight",
    "browInnerUp",
    "browOuterUpLeft",
    "browOuterUpRight",
    "cheekPuff",
    "cheekSquintLeft",
    "cheekSquintRight",
    "eyeBlinkLeft",
    "eyeBlinkRight",
    "eyeLookDownLeft",
    "eyeLookDownRight",
    "eyeLookInLeft",
    "eyeLookInRight",
    "eyeLookOutLeft",
    "eyeLookOutRight",
    "eyeLookUpLeft",
    "eyeLookUpRight",
    "eyeSquintLeft",
    "eyeSquintRight",
    "eyeWideLeft",
    "eyeWideRight",
    "jawForward",
    "jawLeft",
    "jawOpen",
    "jawRight",
    "mouthClose",
    "mouthDimpleLeft",
    "mouthDimpleRight",
    "mouthFrownLeft",
    "mouthFrownRight",
    "mouthFunnel",
    "mouthLeft",
    "mouthLowerDownLeft",
    "mouthLowerDownRight",
    "mouthPressLeft",
    "mouthPressRight",
    "mouthPucker",
    "mouthRight",
    "mouthRollLower",
    "mouthRollUpper",
    "mouthShrugLower",
    "mouthShrugUpper",
    "mouthSmileLeft",
    "mouthSmileRight",
    "mouthStretchLeft",
    "mouthStretchRight",
    "mouthUpperUpLeft",
    "mouthUpperUpRight",
    "noseSneerLeft",
    "noseSneerRight",
    "tongueOut",
];

/// Bone channels: `<bone>.<component>`. Rotations in radians,
/// translations in metres. Sorted byte-wise. (Tongue protrusion
/// is the `tongueOut` blendshape plus `tongue.translation.z`;
/// there is deliberately no separate tongueOut bone channel.)
pub const BONE_CHANNELS: [&str; 10] = [
    "eyeLeft.rotation.x",
    "eyeLeft.rotation.y",
    "eyeRight.rotation.x",
    "eyeRight.rotation.y",
    "jaw.rotation.x",
    "jaw.rotation.y",
    "jaw.rotation.z",
    "tongue.translation.x",
    "tongue.translation.y",
    "tongue.translation.z",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChannelKind {
    Blendshape,
    Bone,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Channel {
    pub name: String,
    pub kind: ChannelKind,
    pub values: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Provenance {
    /// "audio2face-3d-sdk" | "synthetic-fixture" | "editor-census".
    pub source: String,
    /// Model id / fixture seed / editor + action name.
    pub source_detail: String,
    /// sha256 of the importer input bytes, or the fixture spec.
    pub input_sha256: String,
    pub converter: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CurveSet {
    pub format: String,
    pub fps: u32,
    pub frame_count: usize,
    pub provenance: Provenance,
    /// Sorted by name, byte-wise. Enforced by `validate`.
    pub channels: Vec<Channel>,
}

/// Which registry a name belongs to, if any.
pub fn classify(name: &str) -> Option<ChannelKind> {
    if ARKIT_52.contains(&name) {
        Some(ChannelKind::Blendshape)
    } else if BONE_CHANNELS.contains(&name) {
        Some(ChannelKind::Bone)
    } else {
        None
    }
}

impl CurveSet {
    pub fn new(fps: u32, frame_count: usize, provenance: Provenance) -> Self {
        CurveSet {
            format: FORMAT_ID.to_string(),
            fps,
            frame_count,
            provenance,
            channels: Vec::new(),
        }
    }

    /// Insert a channel, keeping the sort order. Duplicate names
    /// are a hard error — a merged channel would be a silent edit.
    pub fn push(&mut self, channel: Channel) -> Result<(), BridgeError> {
        if self.channels.iter().any(|c| c.name == channel.name) {
            return Err(BridgeError::InvalidDocument(format!(
                "duplicate channel {}",
                channel.name
            )));
        }
        self.channels.push(channel);
        self.channels.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(())
    }

    pub fn channel(&self, name: &str) -> Option<&Channel> {
        self.channels.iter().find(|c| c.name == name)
    }

    /// Structural law of the format (FORMAT.md): right format id,
    /// every channel registered, correctly kinded, correctly
    /// lengthed, finite; blendshapes may leave [0, 1] in a raw
    /// document but `validate` reports them via `out_of_range`
    /// rather than failing — census owns that judgement.
    pub fn validate(&self) -> Result<(), BridgeError> {
        if self.format != FORMAT_ID {
            return Err(BridgeError::InvalidDocument(format!(
                "format {:?}, expected {FORMAT_ID:?}",
                self.format
            )));
        }
        if self.fps == 0 {
            return Err(BridgeError::InvalidDocument("fps is 0".into()));
        }
        let mut prev: Option<&str> = None;
        for ch in &self.channels {
            match classify(&ch.name) {
                Some(kind) if kind == ch.kind => {}
                Some(_) => {
                    return Err(BridgeError::InvalidDocument(format!(
                        "channel {} kinded {:?}, registry says otherwise",
                        ch.name, ch.kind
                    )));
                }
                None => {
                    return Err(BridgeError::InvalidDocument(format!(
                        "channel {} is in no registry",
                        ch.name
                    )));
                }
            }
            if ch.values.len() != self.frame_count {
                return Err(BridgeError::LengthMismatch {
                    channel: ch.name.clone(),
                    expected: self.frame_count,
                    found: ch.values.len(),
                });
            }
            for (i, v) in ch.values.iter().enumerate() {
                if !v.is_finite() {
                    return Err(BridgeError::NonFinite {
                        channel: ch.name.clone(),
                        frame: i,
                    });
                }
            }
            if let Some(p) = prev {
                if p >= ch.name.as_str() {
                    return Err(BridgeError::InvalidDocument(format!(
                        "channels not sorted: {p} before {}",
                        ch.name
                    )));
                }
            }
            prev = Some(&ch.name);
        }
        Ok(())
    }

    /// Count of blendshape samples outside [0, 1], per channel.
    /// Reported, never clamped: an A2F overshoot is evidence about
    /// the proposer, and an adapter that clamps does so on record.
    pub fn out_of_range(&self) -> Vec<(String, usize)> {
        let mut out = Vec::new();
        for ch in &self.channels {
            if ch.kind == ChannelKind::Blendshape {
                let n = ch.values.iter().filter(|v| **v < 0.0 || **v > 1.0).count();
                if n > 0 {
                    out.push((ch.name.clone(), n));
                }
            }
        }
        out
    }

    /// Canonical serialisation: the bytes that get hashed, diffed
    /// and archived. serde_json over the sorted struct is stable
    /// for identical values; no pretty-printing, no clocks.
    pub fn to_bytes(&self) -> Result<Vec<u8>, BridgeError> {
        Ok(serde_json::to_vec(self)?)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, BridgeError> {
        let set: CurveSet = serde_json::from_slice(bytes)?;
        set.validate()?;
        Ok(set)
    }

    pub fn sha256_hex(&self) -> Result<String, BridgeError> {
        use sha2::{Digest, Sha256};
        let bytes = self.to_bytes()?;
        Ok(format!("{:x}", Sha256::digest(&bytes)))
    }
}
