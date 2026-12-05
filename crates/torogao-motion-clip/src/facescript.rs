//! Face-script compilation (face-animation programme,
//! Stage 4): orchestrate the facesolve solvers — gaze,
//! blink, tongue — plus AU-resolved expression beats into
//! one `torogao-motion-clip/1` document, with the channel
//! census CONTRACT.md section 8 makes mandatory.
//!
//! The census covers the target base's whole panel: every
//! panel channel is EMITTED (a solver or a beat drove it)
//! or DROPPED with a named reason (no driver in this
//! script; retired gaze slide under D2; missing panel key;
//! missing material receiver). A silent drop is a compiler
//! defect by definition here, so channels a beat names but
//! the panel lacks are censused too, and material channels
//! are never emitted into a base that has no receiver for
//! them (CONTRACT.md section 4). The receivers are Stage 5
//! work ([`crate::matrecv`]): a base declares them in the
//! script input's receiver set. A channel with no receiver
//! is a named drop; a received channel is EMITTED — into
//! the compile's companion motion-clip/2 document
//! ([`crate::matclip2`]), because a /1 track id cannot
//! carry a dotted channel name (SPEC.md section 1.3,
//! TMC-201) and the Owner format ruling of 2026-12-04
//! carries `mat.*` tracks in /2. The census's `emitted`
//! spans both output documents.
//!
//! Compilation is deterministic (D-1397 twin law): the
//! solvers are pure, the expression envelopes are pure, and
//! the emitted document is the crate validator's canonical
//! serialization of the assembled clip.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::error::ClipError;
use crate::facesolve::{
    BlinkSolveInput, FRAMES_MAX_SOLVE, GazeSolveInput, LEFT_EYE_BONE, RIGHT_EYE_BONE, SolveError,
    TONGUE_BONES, TONGUE_CHANNEL, TongueBeat, TongueSolveInput, blink_channel_track,
    check_beat_range, eye_bone_track, generate_blink_track, solve_gaze_track, solve_tongue_track,
    tongue_bone_track, tongue_channel_track,
};
use crate::facetrack::{
    BlinkBlock, FaceChannelClass, FaceContractError, classify_face_channel,
    validate_material_value, validate_pattern_sum,
};
use crate::matclip2::{MaterialClip2Error, emit_material_clip2};
use crate::matrecv::MaterialReceiverSet;
use crate::model::{BoneTrack, ChannelTrack, Interpolation, ScalarKey};
use crate::validate::parse_document;

/// The gaze slide keys retired by D2 (Stage 2 record: the
/// slides are kept inert on the base and never emitted as
/// gaze drivers; gaze is bone-driven). A beat naming one is
/// a named census drop, never an emission.
pub const RETIRED_GAZE_SLIDES: [&str; 4] = [
    "Fac_Eye_Gaze_L",
    "Fac_Eye_Gaze_R",
    "Fac_Eye_MidDown",
    "Fac_Eye_MidUp",
];

/// Envelope attack/release ramp for one expression beat,
/// in frames at 60 Hz (shortens to half the beat when the
/// beat is shorter than twice the ramp).
pub const EXPRESSION_RAMP_FRAMES: u32 = 9;
/// Maximum expression beats in one script. Bounded work.
pub const EXPRESSION_BEATS_MAX: usize = 512;

/// One AU-resolved expression beat: the AU compiler
/// upstream has already resolved the composition to panel
/// channel weights; this is mechanism the compiler owns
/// (ramps, summing, clamping), never spec data.
#[derive(Debug, Clone, PartialEq)]
pub struct ExpressionBeat {
    /// Frame range `[start, end)` the beat covers.
    pub frames: [u32; 2],
    /// Panel channel -> peak weight, `0.0..=1.0` each.
    pub weights: Vec<(String, f64)>,
}

/// Everything one face-script compile needs.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceScriptInput {
    /// The emitted clip's id.
    pub clip_id: String,
    /// SkeletonDef token the clip binds to.
    pub skeleton_def: String,
    /// SHA-256 of the SkeletonDef document.
    pub skeleton_sha256: String,
    /// Scene frame count.
    pub frames: u32,
    /// PRNG seed for the gaze/blink generators (inside the
    /// spec hash upstream).
    pub seed: u64,
    /// Gaze solve input, if the script directs gaze. Its
    /// frame count must equal `frames`.
    pub gaze: Option<GazeSolveInput>,
    /// Blink block, if the script directs lids.
    pub blink: Option<BlinkBlock>,
    /// AU-resolved expression beats.
    pub expressions: Vec<ExpressionBeat>,
    /// Tongue performance beats.
    pub tongue: Vec<TongueBeat>,
    /// Intended material channels (id -> constant value).
    /// Censused against the target base's receivers in
    /// `material_receivers` (Stage 5): no receiver is the
    /// Stage 4 named drop; a declared receiver means the
    /// channel is emitted into the compile's companion
    /// motion-clip/2 document ([`crate::matclip2`]) — the
    /// /1 format's id grammar cannot carry a dotted
    /// channel name (SPEC 1.3, TMC-201), and the Owner
    /// ruling of 2026-12-04 carries `mat.*` tracks in /2.
    pub material: Vec<(String, f64)>,
    /// The target base's material receivers (Stage 5,
    /// [`crate::matrecv`]): the material analogue of the
    /// panel census. A base that declares none drops every
    /// material channel by name, exactly as before Stage 5.
    pub material_receivers: MaterialReceiverSet,
    /// The target base's panel census: every morph channel
    /// the base carries.
    pub panel: Vec<String>,
}

/// One face-script compilation failure.
#[derive(Debug, Clone, PartialEq)]
pub enum FaceScriptError {
    /// A solver rejected its input.
    Solve(SolveError),
    /// A face-contract rule rejected the script.
    Contract(FaceContractError),
    /// The assembled document failed the crate's own clip
    /// validation — a compiler defect, reported, not hidden.
    Clip(ClipError),
    /// The companion motion-clip/2 emission refused (a
    /// duplicate material channel, or the /2 validator
    /// rejecting the assembled companion document).
    MaterialClip2(MaterialClip2Error),
}

impl std::fmt::Display for FaceScriptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FaceScriptError::Solve(error) => write!(f, "solver: {error}"),
            FaceScriptError::Contract(error) => write!(f, "contract: {error}"),
            FaceScriptError::Clip(error) => write!(f, "clip validation: {error}"),
            FaceScriptError::MaterialClip2(error) => {
                write!(f, "material clip/2 emission: {error}")
            }
        }
    }
}

impl std::error::Error for FaceScriptError {}

impl From<SolveError> for FaceScriptError {
    fn from(error: SolveError) -> Self {
        FaceScriptError::Solve(error)
    }
}

impl From<FaceContractError> for FaceScriptError {
    fn from(error: FaceContractError) -> Self {
        FaceScriptError::Contract(error)
    }
}

impl From<ClipError> for FaceScriptError {
    fn from(error: ClipError) -> Self {
        FaceScriptError::Clip(error)
    }
}

impl From<MaterialClip2Error> for FaceScriptError {
    fn from(error: MaterialClip2Error) -> Self {
        FaceScriptError::MaterialClip2(error)
    }
}

/// One channel's census line (CONTRACT.md section 8).
#[derive(Debug, Clone, PartialEq)]
pub struct CensusEntry {
    /// The channel id.
    pub channel: String,
    /// True when a track for the channel is in the clip.
    pub emitted: bool,
    /// The drop reason, when not emitted.
    pub reason: Option<String>,
}

/// One face-script compile's output.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceScriptOutput {
    /// The clip document, canonical serialization (the
    /// crate validator accepted it; re-parsing this string
    /// reproduces it byte for byte).
    pub clip_json: String,
    /// The companion `torogao-motion-clip/2` document
    /// carrying the received material channels as
    /// parameter tracks ([`crate::matclip2`]), canonical
    /// serialization (the torogao-format validator
    /// accepted it); `None` when no material channel had
    /// a receiver on the target base.
    pub material_clip2_json: Option<String>,
    /// The channel census, sorted by channel id.
    pub census: Vec<CensusEntry>,
    /// Bone tracks emitted into the body group, in clip
    /// order.
    pub bones_emitted: Vec<String>,
}

fn smootherstep(p: f64) -> f64 {
    let p = p.clamp(0.0, 1.0);
    p * p * p * (p * (p * 6.0 - 15.0) + 10.0)
}

fn envelope(frame: u32, beat_frames: [u32; 2], ramp: u32) -> f64 {
    let (start, end) = (beat_frames[0], beat_frames[1]);
    if frame < start || frame >= end {
        return 0.0;
    }
    let ramp = ramp.min((end - start) / 2).max(1);
    let attack = if frame - start < ramp {
        smootherstep((frame - start) as f64 / ramp as f64)
    } else {
        1.0
    };
    let release = if end - frame <= ramp {
        smootherstep((end - frame) as f64 / ramp as f64)
    } else {
        1.0
    };
    attack.min(release)
}

fn scalar_track_json(track: &ChannelTrack) -> Value {
    json!({
        "channel": track.channel,
        "keys": track.keys.iter()
            .map(|k| json!({"frame": k.frame, "value": k.value}))
            .collect::<Vec<_>>(),
    })
}

fn bone_track_json(track: &BoneTrack) -> Value {
    let mut map = serde_json::Map::new();
    map.insert("bone".to_string(), json!(track.bone));
    if let Some(keys) = &track.rotation {
        map.insert(
            "rotation".to_string(),
            json!(
                keys.iter()
                    .map(|k| json!({"frame": k.frame, "value": k.value}))
                    .collect::<Vec<_>>()
            ),
        );
    }
    Value::Object(map)
}

/// Compile one face script into a validated clip plus its
/// channel census. Pure and total over authoring input:
/// every defect the solvers or the contract name returns a
/// typed [`FaceScriptError`]; the assembled document is run
/// through the crate's own validator before it is returned,
/// so an invalid clip is a compile error, never an output.
pub fn compile_face_script(input: &FaceScriptInput) -> Result<FaceScriptOutput, FaceScriptError> {
    if input.frames == 0 || input.frames > FRAMES_MAX_SOLVE {
        return Err(SolveError::InvalidFrames {
            frames: input.frames,
        }
        .into());
    }
    if input.expressions.len() > EXPRESSION_BEATS_MAX {
        return Err(SolveError::TooManyBeats {
            field: "expression beats",
            count: input.expressions.len(),
            max: EXPRESSION_BEATS_MAX,
        }
        .into());
    }
    let panel: Vec<&str> = input.panel.iter().map(String::as_str).collect();
    let in_panel = |channel: &str| panel.contains(&channel);
    let is_retired = |channel: &str| RETIRED_GAZE_SLIDES.contains(&channel);

    let mut body_tracks: Vec<BoneTrack> = Vec::new();
    let mut face_tracks: Vec<ChannelTrack> = Vec::new();
    // channel -> drop reason for channels a beat named but
    // nothing may emit (first reason wins).
    let mut named_drops: BTreeMap<String, String> = BTreeMap::new();
    let mut note_drop = |channel: &str, reason: &str| {
        named_drops
            .entry(channel.to_string())
            .or_insert_with(|| reason.to_string());
    };

    // Gaze (bones) + blink (the saccade-coupled channel).
    let mut saccades = Vec::new();
    if let Some(gaze) = &input.gaze {
        if gaze.frames != input.frames {
            return Err(SolveError::InvalidFrames {
                frames: gaze.frames,
            }
            .into());
        }
        let out = solve_gaze_track(gaze)?;
        saccades = out.saccades.clone();
        body_tracks.push(eye_bone_track(LEFT_EYE_BONE, out.left));
        body_tracks.push(eye_bone_track(RIGHT_EYE_BONE, out.right));
    }
    if let Some(block) = &input.blink {
        let keys = generate_blink_track(&BlinkSolveInput {
            block: block.clone(),
            frames: input.frames,
            seed: input.seed,
            saccades,
        })?;
        face_tracks.push(blink_channel_track(keys));
    }

    // Expression beats -> dense per-channel envelopes.
    let mut driven: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for beat in &input.expressions {
        check_beat_range(beat.frames, input.frames)?;
        for (channel, weight) in &beat.weights {
            if !weight.is_finite() {
                return Err(SolveError::NonFinite {
                    field: "expression weight",
                }
                .into());
            }
            if *weight < 0.0 || *weight > 1.0 {
                return Err(SolveError::BeatValueOutOfRange {
                    field: "expression weight",
                    value: *weight,
                    min: 0.0,
                    max: 1.0,
                }
                .into());
            }
            if is_retired(channel) {
                note_drop(
                    channel,
                    "retired gaze slide (D2): gaze is bone-driven, slides are never emitted",
                );
                continue;
            }
            if !in_panel(channel) {
                note_drop(channel, "missing panel key on the target base");
                continue;
            }
            let track = driven
                .entry(channel.clone())
                .or_insert_with(|| vec![0.0; input.frames as usize]);
            for frame in 0..input.frames {
                let e = envelope(frame, beat.frames, EXPRESSION_RAMP_FRAMES);
                if e > 0.0 {
                    track[frame as usize] += e * weight;
                }
            }
        }
    }
    for (channel, values) in driven {
        let keys: Vec<ScalarKey> = values
            .iter()
            .enumerate()
            .map(|(frame, value)| ScalarKey {
                frame: frame as u32,
                value: value.clamp(0.0, 1.0),
                interpolation: Interpolation::Linear,
            })
            .collect();
        face_tracks.push(ChannelTrack { channel, keys });
    }

    // Tongue: morph channel (panel-bound) + chain bones
    // (skeleton-bound; emitted whenever beats exist).
    if !input.tongue.is_empty() {
        let out = solve_tongue_track(&TongueSolveInput {
            beats: input.tongue.clone(),
            frames: input.frames,
        })?;
        if in_panel(TONGUE_CHANNEL) {
            face_tracks.push(tongue_channel_track(out.morph));
        } else {
            note_drop(TONGUE_CHANNEL, "missing panel key on the target base");
        }
        for (bone, keys) in TONGUE_BONES.iter().zip(out.bones) {
            body_tracks.push(tongue_bone_track(bone, keys));
        }
    }

    // Material intent: validated against the contract
    // table (each value in range; the three iris pattern
    // weights additionally sum to <= 1 per CONTRACT.md
    // section 4), then censused against the target base's
    // Stage 5 receivers. A channel with no receiver is
    // the Stage 4 named drop, unchanged. A received
    // channel is emitted — into the companion
    // motion-clip/2 document assembled below
    // ([`crate::matclip2`]): a torogao-motion-clip/1
    // document can never carry it, because the format's
    // id grammar (SPEC.md section 1.3, TMC-201:
    // `[A-Za-z0-9_-]{1,64}`, no dots) rejects every
    // dotted `mat.*` name as a track target — reproduced
    // in this crate's own validator — and the Owner
    // format ruling of 2026-12-04 carries `mat.*` tracks
    // in motion-clip/2 instead of amending that grammar.
    let pattern_weight = |id: &str| -> f32 {
        input
            .material
            .iter()
            .find(|(channel, _)| channel == id)
            .map(|(_, value)| *value as f32)
            .unwrap_or(0.0)
    };
    if input
        .material
        .iter()
        .any(|(channel, _)| channel.starts_with("mat.iris_pattern_"))
    {
        validate_pattern_sum(
            pattern_weight("mat.iris_pattern_natural"),
            pattern_weight("mat.iris_pattern_heart"),
            pattern_weight("mat.iris_pattern_spiral"),
        )?;
    }
    let mut material_received: Vec<(String, f64)> = Vec::new();
    for (channel, value) in &input.material {
        match classify_face_channel(channel)? {
            FaceChannelClass::Material(_) => {
                validate_material_value(channel, *value as f32)?;
                if input.material_receivers.receives(channel) {
                    material_received.push((channel.clone(), *value));
                } else {
                    note_drop(
                        channel,
                        "missing material receiver on the target base (Stage 5 receivers are declared per base)",
                    );
                }
            }
            FaceChannelClass::Morph => {
                note_drop(channel, "not a material channel");
            }
        }
    }

    // Canonical order (SPEC section 1.2): tracks sorted
    // by target within each group.
    body_tracks.sort_by(|a, b| a.bone.cmp(&b.bone));
    face_tracks.sort_by(|a, b| a.channel.cmp(&b.channel));

    // Assemble the document and run the crate's own
    // validator over it before anything is returned.
    let mut groups: Vec<Value> = Vec::new();
    let mut provenance_groups: Vec<Value> = Vec::new();
    if !body_tracks.is_empty() {
        groups.push(json!({
            "kind": "body",
            "tracks": body_tracks.iter().map(bone_track_json).collect::<Vec<_>>(),
        }));
        provenance_groups.push(json!({
            "group": "body", "source_class": "generated",
            "converter": "torogao-facescript/1",
        }));
    }
    if !face_tracks.is_empty() {
        groups.push(json!({
            "kind": "face",
            "tracks": face_tracks.iter().map(scalar_track_json).collect::<Vec<_>>(),
        }));
        provenance_groups.push(json!({
            "group": "face", "source_class": "generated",
            "converter": "torogao-facescript/1",
        }));
    }
    let document = json!({
        "format": "torogao-motion-clip/1",
        "id": input.clip_id,
        "skeleton": {"def": input.skeleton_def, "sha256": input.skeleton_sha256},
        "frames": input.frames,
        "groups": groups,
        "provenance": {
            "format": "torogao-take-provenance/1",
            "groups": provenance_groups,
        },
    });
    let bytes = serde_json::to_string(&document).expect("document serializes");
    let clip = parse_document(bytes.as_bytes())?;
    let clip_json = clip.to_canonical_json();

    // The material companion: the received channels ride
    // a motion-clip/2 document (Owner ruling 2026-12-04;
    // [`crate::matclip2`]). Emission runs the /2
    // validator over the assembled document before
    // anything is returned, so an invalid companion is a
    // compile error here, never an output — the same law
    // the /1 document above is held to.
    let material_clip2_json = if material_received.is_empty() {
        None
    } else {
        Some(emit_material_clip2(
            &input.clip_id,
            &input.skeleton_sha256,
            input.frames,
            &material_received,
        )?)
    };
    let material_emitted: Vec<String> = material_received
        .iter()
        .map(|(channel, _)| channel.clone())
        .collect();

    // Census: the whole panel, then every extra channel a
    // beat or the material list named.
    let emitted: Vec<&str> = face_tracks.iter().map(|t| t.channel.as_str()).collect();
    let mut census: Vec<CensusEntry> = Vec::new();
    let mut censused: Vec<String> = Vec::new();
    for channel in &input.panel {
        censused.push(channel.clone());
        if emitted.contains(&channel.as_str()) {
            census.push(CensusEntry {
                channel: channel.clone(),
                emitted: true,
                reason: None,
            });
        } else if is_retired(channel) {
            census.push(CensusEntry {
                channel: channel.clone(),
                emitted: false,
                reason: Some(
                    "retired gaze slide (D2): gaze is bone-driven, slides are never emitted"
                        .to_string(),
                ),
            });
        } else if let Some(reason) = named_drops.get(channel.as_str()) {
            census.push(CensusEntry {
                channel: channel.clone(),
                emitted: false,
                reason: Some(reason.clone()),
            });
        } else {
            census.push(CensusEntry {
                channel: channel.clone(),
                emitted: false,
                reason: Some("no driver in this script".to_string()),
            });
        }
    }
    for (channel, reason) in &named_drops {
        if !censused.contains(channel) {
            census.push(CensusEntry {
                channel: channel.clone(),
                emitted: false,
                reason: Some(reason.clone()),
            });
        }
    }
    // Material channels emitted into the companion /2
    // document are censused as emitted (the census spans
    // both output documents; see the module docs).
    for channel in &material_emitted {
        if !censused.contains(channel) {
            census.push(CensusEntry {
                channel: channel.clone(),
                emitted: true,
                reason: None,
            });
        }
    }
    census.sort_by(|a, b| a.channel.cmp(&b.channel));

    Ok(FaceScriptOutput {
        clip_json,
        material_clip2_json,
        census,
        bones_emitted: body_tracks.iter().map(|t| t.bone.clone()).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facesolve::{EyeGeometry, Fixation};
    use crate::facetrack::{BlinkRateClass, SaccadeProfile};

    const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn eye(side: f64) -> EyeGeometry {
        EyeGeometry {
            pivot: [side * 0.031, -0.036, 1.531],
            centre: [side * 0.038294, -0.056989, 1.531176],
            forward: [0.0, -1.0, 0.0],
            rest_quat: [0.0, 0.0, 1.0, 0.0],
        }
    }

    fn script() -> FaceScriptInput {
        FaceScriptInput {
            clip_id: "stage4-proof".to_string(),
            skeleton_def: "torogao-humanoid/1".to_string(),
            skeleton_sha256: SHA.to_string(),
            frames: 120,
            seed: 20261125,
            gaze: Some(GazeSolveInput {
                frames: 120,
                fixations: vec![
                    Fixation {
                        frame: 0,
                        target: [0.0, -1.0, 1.53],
                    },
                    Fixation {
                        frame: 60,
                        target: [0.3, -1.0, 1.60],
                    },
                ],
                profile: SaccadeProfile::default(),
                convergence: 0.5,
                lead_s: None,
                lock_windows: vec![],
                seed: 20261125,
                head_centre: [0.0, -0.057, 1.531],
                eyes: [eye(1.0), eye(-1.0)],
            }),
            blink: Some(BlinkBlock {
                rate_class: BlinkRateClass::Calm,
                ..BlinkBlock::default()
            }),
            expressions: vec![
                ExpressionBeat {
                    frames: [30, 90],
                    weights: vec![
                        ("Fac_Mth_Smile".to_string(), 0.8),
                        ("Fac_Eye_CheekRaise".to_string(), 0.9),
                        ("Fac_Eye_Gaze_L".to_string(), 1.0),
                        ("Fac_Mth_Nope".to_string(), 0.5),
                    ],
                },
                ExpressionBeat {
                    frames: [40, 80],
                    weights: vec![("Fac_Ebr_L_Pinch".to_string(), 0.7)],
                },
            ],
            tongue: vec![TongueBeat {
                frames: [48, 108],
                protrusion: 1.0,
                curl: 0.4,
                lateral: 0.2,
            }],
            material: vec![("mat.flush".to_string(), 0.6)],
            material_receivers: MaterialReceiverSet::default(),
            panel: vec![
                "Fac_Ebr_L_Pinch".to_string(),
                "Fac_Eye_CheekRaise".to_string(),
                "Fac_Eye_Close".to_string(),
                "Fac_Eye_Gaze_L".to_string(),
                "Fac_Eye_Sharp".to_string(),
                "Fac_Mth_Smile".to_string(),
                "Fac_Tng_Out".to_string(),
            ],
        }
    }

    fn census_of(out: &FaceScriptOutput, channel: &str) -> CensusEntry {
        out.census
            .iter()
            .find(|e| e.channel == channel)
            .unwrap_or_else(|| panic!("{channel} censused"))
            .clone()
    }

    #[test]
    fn full_script_compiles_and_censuses() {
        let out = compile_face_script(&script()).expect("compiles");
        // No receiver for mat.flush in this script, so no
        // companion document is emitted.
        assert_eq!(out.material_clip2_json, None);
        // The clip re-validates from its canonical form.
        let clip = parse_document(out.clip_json.as_bytes()).expect("clip validates");
        assert_eq!(clip.to_canonical_json(), out.clip_json);
        assert_eq!(clip.frames, 120);
        // Bones: two eyes + four tongue joints.
        assert_eq!(out.bones_emitted.len(), 6);
        assert!(out.bones_emitted.contains(&"Tongue3".to_string()));
        // Driven channels emitted.
        for channel in [
            "Fac_Eye_Close",
            "Fac_Mth_Smile",
            "Fac_Eye_CheekRaise",
            "Fac_Ebr_L_Pinch",
            "Fac_Tng_Out",
        ] {
            assert!(census_of(&out, channel).emitted, "{channel} emitted");
        }
        // Retired slide: dropped with the D2 reason.
        let slide = census_of(&out, "Fac_Eye_Gaze_L");
        assert!(!slide.emitted);
        assert!(slide.reason.expect("reason").contains("retired"));
        // Undriven panel channel: dropped, named.
        let sharp = census_of(&out, "Fac_Eye_Sharp");
        assert!(!sharp.emitted);
        assert_eq!(sharp.reason.as_deref(), Some("no driver in this script"));
        // Beat-named channel the panel lacks: dropped, named.
        let nope = census_of(&out, "Fac_Mth_Nope");
        assert!(!nope.emitted);
        assert!(nope.reason.expect("reason").contains("missing panel key"));
        // Material: dropped with the Stage 5 receiver reason.
        let flush = census_of(&out, "mat.flush");
        assert!(!flush.emitted);
        assert!(flush.reason.expect("reason").contains("material receiver"));
        // The census covers the whole panel plus extras.
        assert_eq!(out.census.len(), 9);
    }

    #[test]
    fn compile_is_deterministic() {
        let a = compile_face_script(&script()).expect("compiles");
        let b = compile_face_script(&script()).expect("compiles");
        assert_eq!(a, b);
    }

    #[test]
    fn expression_envelope_peaks_inside_the_beat() {
        let out = compile_face_script(&script()).expect("compiles");
        let clip = parse_document(out.clip_json.as_bytes()).expect("clip validates");
        let tracks = clip.face_tracks().expect("face group");
        let smile = tracks
            .iter()
            .find(|t| t.channel == "Fac_Mth_Smile")
            .expect("smile track");
        assert_eq!(smile.keys[0].value, 0.0);
        assert!((smile.keys[60].value - 0.8).abs() < 1e-12);
        assert_eq!(smile.keys[119].value, 0.0);
    }

    #[test]
    fn bad_input_is_typed_error_not_panic() {
        let mut bad = script();
        bad.expressions[0].weights[0].1 = 1.5;
        assert!(matches!(
            compile_face_script(&bad),
            Err(FaceScriptError::Solve(
                SolveError::BeatValueOutOfRange { .. }
            ))
        ));
        let mut bad = script();
        bad.expressions[0].frames = [100, 400];
        assert!(matches!(
            compile_face_script(&bad),
            Err(FaceScriptError::Solve(
                SolveError::BeatRangeOutOfScene { .. }
            ))
        ));
        let mut bad = script();
        bad.material = vec![("mat.flush".to_string(), 2.0)];
        assert!(matches!(
            compile_face_script(&bad),
            Err(FaceScriptError::Contract(
                FaceContractError::OutOfRange { .. }
            ))
        ));
        let mut bad = script();
        bad.material = vec![("mat.bogus".to_string(), 0.5)];
        assert!(matches!(
            compile_face_script(&bad),
            Err(FaceScriptError::Contract(
                FaceContractError::UnknownMaterialChannel { .. }
            ))
        ));
    }

    #[test]
    fn material_channel_with_a_receiver_emits_into_the_clip2_companion() {
        // The format ruling of record (Owner, 2026-12-04):
        // mat.* tracks ride motion-clip/2. The same script
        // whose mat.flush dropped above for a missing
        // receiver now EMITS the channel once the base
        // declares the receiver — into the /2 companion,
        // never into the /1 clip (whose own validator
        // refuses a dotted track, TMC-201, reproduced in
        // the validator test below) — and the census
        // counts it emitted, not dropped.
        let mut input = script();
        input.material_receivers =
            MaterialReceiverSet::build([("mat.flush".to_string(), "blush_intensity".to_string())])
                .expect("receiver set builds");
        let out = compile_face_script(&input).expect("compiles");
        let flush = census_of(&out, "mat.flush");
        assert!(flush.emitted);
        assert_eq!(flush.reason, None);
        // The compiled clip still validates and carries no
        // mat.* track (its own validator would refuse one).
        let clip = parse_document(out.clip_json.as_bytes()).expect("clip validates");
        let tracks = clip.face_tracks().expect("face group");
        assert!(tracks.iter().all(|t| !t.channel.starts_with("mat.")));
        // The companion carries the channel and lands back
        // on the receiver with the identical value.
        let companion = out.material_clip2_json.clone().expect("companion emitted");
        let landed = crate::matclip2::land_material_clip2(&companion, &input.material_receivers)
            .expect("companion lands");
        assert_eq!(
            landed,
            vec![crate::matclip2::LandedMaterial {
                channel: "mat.flush".to_string(),
                property: "blush_intensity".to_string(),
                value: 0.6,
            }]
        );
        // The census still covers panel + extras, no more.
        assert_eq!(out.census.len(), 9);
    }

    #[test]
    fn material_full_set_compiles_emits_and_lands() {
        // The end-to-end gate for the ruling: every
        // contract channel as script intent, the full
        // receiver set as the base — the companion carries
        // all six and the landing reproduces the intent
        // exactly (channel, property, value).
        let mut input = script();
        input.material = vec![
            ("mat.iris_emissive_hue".to_string(), 200.0),
            ("mat.iris_emissive_intensity".to_string(), 0.8),
            ("mat.iris_pattern_natural".to_string(), 0.2),
            ("mat.iris_pattern_heart".to_string(), 0.3),
            ("mat.iris_pattern_spiral".to_string(), 0.1),
            ("mat.flush".to_string(), 0.6),
        ];
        input.material_receivers = crate::matrecv::full_receiver_set();
        let out = compile_face_script(&input).expect("compiles");
        for (channel, _) in &input.material {
            let entry = census_of(&out, channel);
            assert!(entry.emitted, "{channel} censused emitted");
            assert_eq!(entry.reason, None);
        }
        let companion = out.material_clip2_json.clone().expect("companion emitted");
        let landed = crate::matclip2::land_material_clip2(&companion, &input.material_receivers)
            .expect("companion lands");
        assert_eq!(landed.len(), input.material.len());
        for (channel, value) in &input.material {
            let entry = landed
                .iter()
                .find(|l| &l.channel == channel)
                .unwrap_or_else(|| panic!("{channel} landed"));
            assert_eq!(entry.value, *value, "{channel} value identical");
        }
    }

    #[test]
    fn dotted_channel_track_is_refused_by_the_clip_validator() {
        // The reproduction behind the companion route: a
        // /1 document whose face group carries a dotted
        // channel name is refused by the crate's own
        // validator (SPEC 1.3 id grammar, TMC-201) — which
        // is why received material channels ride the
        // motion-clip/2 companion (Owner ruling,
        // 2026-12-04) instead of a /1 track; the /1 grammar
        // was not amended.
        let mut input = script();
        input.material = vec![];
        input.material_receivers = MaterialReceiverSet::default();
        let out = compile_face_script(&input).expect("compiles");
        let mut document: serde_json::Value =
            serde_json::from_str(&out.clip_json).expect("clip json parses");
        document["groups"]
            .as_array_mut()
            .expect("groups")
            .iter_mut()
            .find(|group| group["kind"] == "face")
            .expect("face group")["tracks"]
            .as_array_mut()
            .expect("tracks")
            .push(serde_json::json!({
                "channel": "mat.flush",
                "keys": [{ "frame": 0, "value": 0.6 }],
            }));
        let bytes = serde_json::to_string(&document).expect("serializes");
        let error = parse_document(bytes.as_bytes()).expect_err("dotted channel must refuse");
        assert_eq!(error.code(), "TMC-201");
    }

    #[test]
    fn pattern_weights_over_one_are_refused() {
        // CONTRACT.md section 4: the three iris pattern
        // weights sum to <= 1 at every frame; constant
        // material intent is checked before any emission.
        let mut input = script();
        input.material = vec![
            ("mat.iris_pattern_heart".to_string(), 0.7),
            ("mat.iris_pattern_spiral".to_string(), 0.7),
        ];
        input.material_receivers = crate::matrecv::full_receiver_set();
        assert!(matches!(
            compile_face_script(&input),
            Err(FaceScriptError::Contract(
                FaceContractError::PatternSumExceeded { .. }
            ))
        ));
    }

    #[test]
    fn tongue_morph_drops_when_panel_lacks_it() {
        let mut input = script();
        input.panel.retain(|c| c != "Fac_Tng_Out");
        let out = compile_face_script(&input).expect("compiles");
        let entry = census_of(&out, "Fac_Tng_Out");
        assert!(!entry.emitted);
        assert!(entry.reason.expect("reason").contains("missing panel key"));
        // The bones still emit: they bind to the skeleton.
        assert_eq!(out.bones_emitted.len(), 6);
    }
}
