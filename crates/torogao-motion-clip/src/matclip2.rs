//! Material channels in `torogao-motion-clip/2` documents
//! (face-animation programme, Stage 5 follow-on; Owner
//! format ruling, 2026-12-04).
//!
//! The Stage 5 receivers ([`crate::matrecv`]) made every
//! reserved `mat.*` channel receivable, but emission into a
//! `torogao-motion-clip/1` document is impossible: SPEC.md
//! section 1.3 admits no dots in a track id (validator code
//! TMC-201), and the ruling did not amend that grammar.
//! Instead, received material channels are carried as
//! tracks in a motion-clip/2 document — the /2 channel
//! target `{kind: "parameter", name, property: "value"}`
//! takes the channel name as a free string (FORMATS.md:
//! "a named scalar `parameter`'s `value`"), so a dotted
//! `mat.*` name needs no format change at all.
//!
//! Two surfaces, both fail-closed:
//!
//! - [`emit_material_clip2`] builds the companion /2
//!   document for one compile's received material intent:
//!   one parameter channel per channel, a single `step`
//!   key at frame 0 carrying the constant (the /2
//!   evaluator holds end values outside the keyed span,
//!   so one key is the whole constant). The document is
//!   run through the torogao-format validator before it
//!   is returned — an invalid companion is an error,
//!   never an output — and serialised in the format's
//!   canonical form, so emission is deterministic
//!   (D-1397 twin law). The document is a *working*
//!   document: freezing it is the freeze pipeline's act,
//!   not the compiler's.
//! - [`land_material_clip2`] is the receiving end: it
//!   validates a /2 document, evaluates its parameter
//!   channels through the torogao-format evaluator, and
//!   lands each `mat.*` channel on the property a
//!   [`MaterialReceiverSet`] binds it to. A `mat.*`
//!   channel the contract does not reserve, one the
//!   receiver set does not declare, one whose value is
//!   out of its contract range, or one that is not
//!   constant over the clip's range refuses the whole
//!   landing by name — material intent is constant by
//!   definition here, so a varying channel is never
//!   silently flattened to a single value. Parameter
//!   channels outside the `mat.` namespace are not this
//!   surface's business and are ignored.

use std::fmt;

use serde_json::json;

use torogao_format::motion_clip::{canonical_bytes, validate_clip, validate_document};
use torogao_format::motion_clip_eval::{TargetKind, parse_clip2};

use crate::facetrack::{
    FaceChannelClass, FaceContractError, classify_face_channel, validate_material_value,
};
use crate::matrecv::MaterialReceiverSet;

/// One landed material channel: the channel, the
/// property the receiver binds it to, and the constant
/// value the /2 track carries.
#[derive(Debug, Clone, PartialEq)]
pub struct LandedMaterial {
    /// The reserved channel id (`mat.*`).
    pub channel: String,
    /// The material property the receiver declares.
    pub property: String,
    /// The landed constant value.
    pub value: f64,
}

/// Why a material /2 emission or landing was refused.
/// Expected failures (bad authoring input, a foreign or
/// varying document) return this; nothing here panics on
/// external data.
#[derive(Debug, Clone, PartialEq)]
pub enum MaterialClip2Error {
    /// The /2 validator or evaluator refused the
    /// document; the format crate's stable code and
    /// message are carried verbatim.
    Document {
        /// The format crate's `TG-CLIP-*` code.
        code: String,
        /// The format crate's human message.
        message: String,
    },
    /// A face-contract rule refused the channel (an
    /// unreserved `mat.*` id, or a value out of range).
    Contract(FaceContractError),
    /// The receiver set declares no receiver for this
    /// channel, so nothing may land it.
    MissingReceiver {
        /// The channel with no receiver.
        channel: String,
    },
    /// The channel's track is not constant over the
    /// clip's range (keys disagree, or a cubic segment
    /// carries a non-zero tangent): material intent is
    /// a constant, so the landing refuses rather than
    /// flattening the variation.
    NonConstant {
        /// The varying channel.
        channel: String,
    },
    /// Emission was asked to carry the same channel
    /// twice; one channel carries one constant.
    DuplicateChannel {
        /// The duplicated channel id.
        channel: String,
    },
    /// Emission was asked to carry no channels; a /2
    /// document must carry at least one channel, and an
    /// empty material set is no emission at all.
    EmptyEmission,
    /// A value to emit is not finite; the format admits
    /// finite components only.
    NonFiniteValue {
        /// The channel carrying the non-finite value.
        channel: String,
    },
}

impl fmt::Display for MaterialClip2Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MaterialClip2Error::Document { code, message } => {
                write!(f, "motion-clip/2 document refused: {code}: {message}")
            }
            MaterialClip2Error::Contract(error) => write!(f, "face contract: {error}"),
            MaterialClip2Error::MissingReceiver { channel } => {
                write!(f, "no material receiver declared for `{channel}`")
            }
            MaterialClip2Error::NonConstant { channel } => {
                write!(
                    f,
                    "material channel `{channel}` is not constant over the clip range"
                )
            }
            MaterialClip2Error::DuplicateChannel { channel } => {
                write!(f, "material channel `{channel}` named twice")
            }
            MaterialClip2Error::EmptyEmission => {
                write!(f, "no material channels to emit")
            }
            MaterialClip2Error::NonFiniteValue { channel } => {
                write!(f, "material channel `{channel}` carries a non-finite value")
            }
        }
    }
}

impl std::error::Error for MaterialClip2Error {}

impl From<FaceContractError> for MaterialClip2Error {
    fn from(error: FaceContractError) -> Self {
        MaterialClip2Error::Contract(error)
    }
}

/// Build the companion motion-clip/2 document carrying
/// `channels` — `(channel id, constant value)` pairs —
/// as parameter tracks, and return its canonical
/// serialization. The document names `clip_id`, binds
/// the same skeleton hash the /1 compile binds, runs at
/// the face-script compiler's canonical 60 Hz, and spans
/// frames `0..frames`.
///
/// The caller owns contract validation (channel ids and
/// value ranges, via [`crate::facetrack`]); this surface
/// owns the document: duplicates and non-finite values
/// refuse here, and the assembled document must pass the
/// torogao-format validator or the emission is an error.
pub fn emit_material_clip2(
    clip_id: &str,
    skeleton_sha256: &str,
    frames: u32,
    channels: &[(String, f64)],
) -> Result<String, MaterialClip2Error> {
    if channels.is_empty() {
        return Err(MaterialClip2Error::EmptyEmission);
    }
    // Canonical order: channels sorted by id, so the
    // emission is a pure function of the intent set.
    let mut sorted: Vec<&(String, f64)> = channels.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    for pair in sorted.windows(2) {
        if pair[0].0 == pair[1].0 {
            return Err(MaterialClip2Error::DuplicateChannel {
                channel: pair[0].0.clone(),
            });
        }
    }
    let mut channel_docs = Vec::with_capacity(sorted.len());
    for (channel, value) in &sorted {
        if !value.is_finite() {
            return Err(MaterialClip2Error::NonFiniteValue {
                channel: (*channel).clone(),
            });
        }
        channel_docs.push(json!({
            "target": {"kind": "parameter", "name": channel, "property": "value"},
            "keys": [{"frame": 0, "value": value, "interp": "step"}],
        }));
    }
    let document = json!({
        "format": "torogao-motion-clip/2",
        "name": clip_id,
        "rig": skeleton_sha256,
        "rate": {"num": 60, "den": 1},
        "range": {"start": 0, "end": i64::from(frames) - 1},
        "channels": channel_docs,
        "op_log": [{
            "seq": 0,
            "actor": "converter",
            "session": "torogao-facescript/1",
            "op": "emit-material-clip2",
        }],
    });
    validate_document(&document).map_err(|error| MaterialClip2Error::Document {
        code: error.code().to_string(),
        message: error.message().to_string(),
    })?;
    Ok(canonical_bytes(&document))
}

/// Land a motion-clip/2 document's material channels on
/// `receivers`: validate the document, evaluate its
/// parameter channels, and return one [`LandedMaterial`]
/// per `mat.*` channel, sorted by channel id. The whole
/// landing refuses on the first defect named in the
/// module docs; a partial landing is never returned.
pub fn land_material_clip2(
    clip2_json: &str,
    receivers: &MaterialReceiverSet,
) -> Result<Vec<LandedMaterial>, MaterialClip2Error> {
    validate_clip(clip2_json.as_bytes()).map_err(|error| MaterialClip2Error::Document {
        code: error.code().to_string(),
        message: error.message().to_string(),
    })?;
    let clip =
        parse_clip2(clip2_json.as_bytes()).map_err(|error| MaterialClip2Error::Document {
            code: error.code().to_string(),
            message: error.message().to_string(),
        })?;
    let mut landed: Vec<LandedMaterial> = Vec::new();
    for channel in &clip.channels {
        if channel.target.kind != TargetKind::Parameter || !channel.target.name.starts_with("mat.")
        {
            continue;
        }
        let name = channel.target.name.as_str();
        match classify_face_channel(name)? {
            FaceChannelClass::Material(_) => {}
            FaceChannelClass::Morph => {
                return Err(MaterialClip2Error::Contract(
                    FaceContractError::UnknownMaterialChannel {
                        channel: name.to_string(),
                    },
                ));
            }
        }
        let Some(receiver) = receivers.receiver(name) else {
            return Err(MaterialClip2Error::MissingReceiver {
                channel: name.to_string(),
            });
        };
        // Constancy: every key carries the same scalar
        // and no cubic tangent bends the segments between
        // them (Hermite with equal values and zero
        // tangents is the constant; anything else is a
        // varying channel, refused, never flattened).
        let first = channel.keys[0].value[0];
        let constant = channel.keys.iter().all(|key| {
            key.value.len() == 1
                && key.value[0] == first
                && key
                    .in_tangent
                    .as_ref()
                    .is_none_or(|t| t.iter().all(|c| *c == 0.0))
                && key
                    .out_tangent
                    .as_ref()
                    .is_none_or(|t| t.iter().all(|c| *c == 0.0))
        });
        if !constant {
            return Err(MaterialClip2Error::NonConstant {
                channel: name.to_string(),
            });
        }
        validate_material_value(name, first as f32)?;
        landed.push(LandedMaterial {
            channel: name.to_string(),
            property: receiver.property.clone(),
            value: first,
        });
    }
    landed.sort_by(|a, b| a.channel.cmp(&b.channel));
    Ok(landed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    use crate::facetrack::MATERIAL_CHANNELS;
    use crate::matrecv::full_receiver_set;

    const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    /// One in-range constant per contract channel (the
    /// three pattern weights sum to 0.6 <= 1).
    fn full_intent() -> Vec<(String, f64)> {
        vec![
            ("mat.iris_emissive_hue".to_string(), 200.0),
            ("mat.iris_emissive_intensity".to_string(), 0.8),
            ("mat.iris_pattern_natural".to_string(), 0.2),
            ("mat.iris_pattern_heart".to_string(), 0.3),
            ("mat.iris_pattern_spiral".to_string(), 0.1),
            ("mat.flush".to_string(), 0.6),
        ]
    }

    #[test]
    fn emission_validates_and_is_deterministic() {
        let a = emit_material_clip2("mat-proof", SHA, 120, &full_intent()).expect("emits");
        let b = emit_material_clip2("mat-proof", SHA, 120, &full_intent()).expect("emits");
        assert_eq!(a, b, "twin emission is byte-identical");
        // The emitted document passes the format validator
        // in its canonical form, with one channel per
        // contract channel.
        let doc: Value = serde_json::from_str(&a).expect("canonical form parses");
        let report = validate_document(&doc).expect("validator accepts");
        assert_eq!(report.channels, MATERIAL_CHANNELS.len());
        assert_eq!(report.keys, MATERIAL_CHANNELS.len());
        // The evaluator reads every constant back, at the
        // start, middle, and end of the range alike.
        let clip = parse_clip2(a.as_bytes()).expect("evaluator parses");
        assert_eq!(clip.parameter_count(), MATERIAL_CHANNELS.len());
        for channel in &clip.channels {
            let intent = full_intent()
                .iter()
                .find(|(id, _)| id == &channel.target.name)
                .map(|(_, v)| *v)
                .expect("channel is in the intent");
            for t in [0.0, 59.5, 119.0] {
                assert_eq!(
                    channel.sample(t),
                    vec![intent],
                    "{} at {t}",
                    channel.target.name
                );
            }
        }
    }

    #[test]
    fn round_trip_lands_every_channel_with_identical_values() {
        let intent = full_intent();
        let emitted = emit_material_clip2("mat-proof", SHA, 120, &intent).expect("emits");
        let landed = land_material_clip2(&emitted, &full_receiver_set()).expect("lands");
        assert_eq!(landed.len(), intent.len());
        for (channel, value) in &intent {
            let entry = landed
                .iter()
                .find(|l| &l.channel == channel)
                .unwrap_or_else(|| panic!("{channel} landed"));
            assert_eq!(entry.value, *value, "{channel} value identical");
            assert_eq!(
                entry.property,
                channel.strip_prefix("mat.").expect("prefixed"),
                "{channel} binds the property its receiver declares"
            );
        }
    }

    #[test]
    fn landing_refuses_a_channel_with_no_receiver() {
        let emitted = emit_material_clip2("mat-proof", SHA, 120, &[("mat.flush".to_string(), 0.6)])
            .expect("emits");
        let error = land_material_clip2(&emitted, &MaterialReceiverSet::default())
            .expect_err("no receiver must refuse");
        assert_eq!(
            error,
            MaterialClip2Error::MissingReceiver {
                channel: "mat.flush".to_string()
            }
        );
    }

    #[test]
    fn landing_refuses_an_unreserved_mat_channel() {
        // Planted control: a hand-built document carrying
        // a `mat.*` name the contract does not reserve.
        // The format validator accepts it (a parameter
        // name is a free string); the landing is where
        // the contract bites.
        let doc = json!({
            "format": "torogao-motion-clip/2",
            "name": "planted",
            "rig": SHA,
            "rate": {"num": 60, "den": 1},
            "range": {"start": 0, "end": 119},
            "channels": [{
                "target": {"kind": "parameter", "name": "mat.iris_pattern_hexagram", "property": "value"},
                "keys": [{"frame": 0, "value": 0.5, "interp": "step"}],
            }],
            "op_log": [{"seq": 0, "actor": "converter", "session": "test", "op": "author"}],
        });
        let text = serde_json::to_string(&doc).expect("serializes");
        let error = land_material_clip2(&text, &full_receiver_set())
            .expect_err("unreserved channel must refuse");
        assert!(matches!(
            error,
            MaterialClip2Error::Contract(FaceContractError::UnknownMaterialChannel { .. })
        ));
    }

    #[test]
    fn landing_refuses_a_varying_material_channel() {
        // A mat.flush that ramps is not material intent;
        // the landing refuses it instead of flattening.
        let doc = json!({
            "format": "torogao-motion-clip/2",
            "name": "varying",
            "rig": SHA,
            "rate": {"num": 60, "den": 1},
            "range": {"start": 0, "end": 119},
            "channels": [{
                "target": {"kind": "parameter", "name": "mat.flush", "property": "value"},
                "keys": [
                    {"frame": 0, "value": 0.2, "interp": "linear"},
                    {"frame": 119, "value": 0.8, "interp": "step"},
                ],
            }],
            "op_log": [{"seq": 0, "actor": "converter", "session": "test", "op": "author"}],
        });
        let text = serde_json::to_string(&doc).expect("serializes");
        let error = land_material_clip2(&text, &full_receiver_set())
            .expect_err("varying channel must refuse");
        assert_eq!(
            error,
            MaterialClip2Error::NonConstant {
                channel: "mat.flush".to_string()
            }
        );
    }

    #[test]
    fn landing_refuses_a_clip1_stamp() {
        let error = land_material_clip2(
            "{\"format\": \"torogao-motion-clip/1\"}",
            &full_receiver_set(),
        )
        .expect_err("a /1 document is not a /2 document");
        assert!(matches!(
            error,
            MaterialClip2Error::Document { ref code, .. } if code == "TG-CLIP-FORMAT"
        ));
    }

    #[test]
    fn emission_refuses_duplicates_empty_and_non_finite() {
        let duplicate = emit_material_clip2(
            "mat-proof",
            SHA,
            120,
            &[
                ("mat.flush".to_string(), 0.5),
                ("mat.flush".to_string(), 0.5),
            ],
        )
        .expect_err("duplicate channel must refuse");
        assert_eq!(
            duplicate,
            MaterialClip2Error::DuplicateChannel {
                channel: "mat.flush".to_string()
            }
        );
        assert_eq!(
            emit_material_clip2("mat-proof", SHA, 120, &[]),
            Err(MaterialClip2Error::EmptyEmission)
        );
        let non_finite = emit_material_clip2(
            "mat-proof",
            SHA,
            120,
            &[("mat.flush".to_string(), f64::NAN)],
        )
        .expect_err("non-finite value must refuse");
        assert_eq!(
            non_finite,
            MaterialClip2Error::NonFiniteValue {
                channel: "mat.flush".to_string()
            }
        );
    }
}
