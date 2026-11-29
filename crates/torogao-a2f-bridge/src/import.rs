//! Importer: Audio2Face-3D SDK output -> `torogao-facecurves/1`.
//!
//! The SDK's authoring exports (and its sample tooling) hand over
//! per-frame weight arrays as JSON of the shape:
//!
//! ```text
//! { "fps": 30,
//!   "blendshapeNames": ["jawOpen", ...],
//!   "weights": [[per-frame values...], ...] }   // frame-major
//! ```
//!
//! Joint motion arrives as named scalar tracks in the same style
//! ("jointNames"/"jointValues" is not an SDK spelling; estates
//! feeding joint data use a second document with "channelNames" /
//! "channelValues"). The importer accepts both spellings for the
//! weight table ("weights" frame-major, or "channels" name-major
//! as {name: [values]}) and one optional bone table.
//!
//! Channel discipline: every source name goes through `resolve` —
//! canonical registry hit, alias-table hit (recorded as a rename),
//! or unmapped. Unmapped is an error unless the caller explicitly
//! allows it, and even then the names land in the report. Nothing
//! is dropped silently, ever.

use std::collections::BTreeMap;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::curves::{Channel, CurveSet, Provenance, classify};
use crate::error::BridgeError;

/// Dialect spellings -> canonical registry names. A2F's own
/// exports use canonical ARKit names; the dialects arrive from
/// DCC round-trips (Maya `_L/_R` suffixes, capitalised heads,
/// VRM-style names). Every hit is recorded as a rename.
pub const ALIASES: &[(&str, &str)] = &[
    ("JawOpen", "jawOpen"),
    ("eyeBlink_L", "eyeBlinkLeft"),
    ("eyeBlink_R", "eyeBlinkRight"),
    ("eyeSquint_L", "eyeSquintLeft"),
    ("eyeSquint_R", "eyeSquintRight"),
    ("eyeWide_L", "eyeWideLeft"),
    ("eyeWide_R", "eyeWideRight"),
    ("mouthSmile_L", "mouthSmileLeft"),
    ("mouthSmile_R", "mouthSmileRight"),
    ("mouthFrown_L", "mouthFrownLeft"),
    ("mouthFrown_R", "mouthFrownRight"),
    ("browDown_L", "browDownLeft"),
    ("browDown_R", "browDownRight"),
    ("browOuterUp_L", "browOuterUpLeft"),
    ("browOuterUp_R", "browOuterUpRight"),
    ("noseSneer_L", "noseSneerLeft"),
    ("noseSneer_R", "noseSneerRight"),
    ("cheekSquint_L", "cheekSquintLeft"),
    ("cheekSquint_R", "cheekSquintRight"),
];

fn resolve(name: &str) -> Option<(String, bool)> {
    // (canonical name, was_renamed)
    if classify(name).is_some() {
        return Some((name.to_string(), false));
    }
    for (alias, canonical) in ALIASES {
        if *alias == name {
            return Some((canonical.to_string(), true));
        }
    }
    None
}

#[derive(Debug, Default)]
pub struct ImportReport {
    /// (source name, canonical name) for every alias hit.
    pub renamed: Vec<(String, String)>,
    /// Source names excluded under --allow-unmapped.
    pub unmapped: Vec<String>,
    /// Blendshape samples outside [0, 1], per canonical channel.
    pub out_of_range: Vec<(String, usize)>,
}

#[derive(Deserialize)]
struct A2fExport {
    fps: Option<u32>,
    #[serde(rename = "blendshapeNames")]
    blendshape_names: Option<Vec<String>>,
    /// Frame-major weights: weights[frame][channel].
    weights: Option<Vec<Vec<f32>>>,
    /// Name-major alternative spelling.
    channels: Option<BTreeMap<String, Vec<f32>>>,
    /// Optional bone-channel table, name-major, canonical names.
    bone_channels: Option<BTreeMap<String, Vec<f32>>>,
}

/// Import one SDK export document (raw bytes, so provenance can
/// hash exactly what was consumed).
pub fn import_a2f_json(
    input: &[u8],
    source_detail: &str,
    allow_unmapped: bool,
) -> Result<(CurveSet, ImportReport), BridgeError> {
    let export: A2fExport =
        serde_json::from_slice(input).map_err(|e| BridgeError::BadInput(e.to_string()))?;
    let fps = export.fps.unwrap_or(30);
    if fps == 0 {
        return Err(BridgeError::BadInput("fps is 0".into()));
    }

    // Normalise both spellings into name -> values.
    let mut table: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    if let Some(map) = export.channels {
        table.extend(map);
    }
    if let (Some(names), Some(frames)) = (export.blendshape_names, export.weights) {
        for (ci, name) in names.iter().enumerate() {
            let mut col = Vec::with_capacity(frames.len());
            for (fi, frame) in frames.iter().enumerate() {
                let v = frame.get(ci).ok_or_else(|| {
                    BridgeError::BadInput(format!(
                        "weights frame {fi} has {} values, expected {}",
                        frame.len(),
                        names.len()
                    ))
                })?;
                col.push(*v);
            }
            table.insert(name.clone(), col);
        }
    }
    if table.is_empty() {
        return Err(BridgeError::BadInput(
            "no weight table: expected blendshapeNames+weights or channels".into(),
        ));
    }
    if let Some(bones) = export.bone_channels {
        for (name, values) in bones {
            table.insert(name, values);
        }
    }

    let frame_count = table
        .values()
        .next()
        .map(|v| v.len())
        .ok_or_else(|| BridgeError::BadInput("empty weight table".into()))?;

    let input_sha256 = format!("{:x}", Sha256::digest(input));
    let mut set = CurveSet::new(
        fps,
        frame_count,
        Provenance {
            source: "audio2face-3d-sdk".into(),
            source_detail: source_detail.to_string(),
            input_sha256,
            converter: format!("torogao-a2f-bridge {}", env!("CARGO_PKG_VERSION")),
        },
    );

    let mut report = ImportReport::default();
    let mut unmapped: Vec<String> = Vec::new();
    for (name, values) in table {
        match resolve(&name) {
            Some((canonical, renamed)) => {
                if renamed {
                    report.renamed.push((name.clone(), canonical.clone()));
                }
                let kind = classify(&canonical).expect("resolved name is registered");
                set.push(Channel {
                    name: canonical,
                    kind,
                    values,
                })?;
            }
            None => unmapped.push(name),
        }
    }
    if !unmapped.is_empty() {
        if allow_unmapped {
            report.unmapped = unmapped;
        } else {
            return Err(BridgeError::UnmappedChannels(unmapped));
        }
    }
    set.validate()?;
    report.out_of_range = set.out_of_range();
    Ok((set, report))
}
