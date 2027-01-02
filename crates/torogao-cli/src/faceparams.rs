//! `estate-faceparams/1` extended take reading, validation
//! and baking (VTuber grill item 3, torogao leg).
//!
//! The stream format of record is the C4 facetrack design
//! (estate-faceparams/1) as amended 2026-12-28: the header
//! declares the flat face set in `params` and named parameter
//! groups in `groups`; a frame carries face values in `p`,
//! group channels in `g` (`{group: {channel: value}}`, a group
//! absent from a frame was not present that frame — never held
//! or default-filled), discrete gesture events in `gestures`,
//! and numeric evidence in `aux` (carried, not validated).
//!
//! Groups of record: `pose` (33 MediaPipe pose landmarks x
//! X/Y/Z/V = 132 channels), `hand_left` / `hand_right` (21 hand
//! landmarks x X/Y/Z = 63 each). Channel ids are the PascalCased
//! landmark name + `_` + axis. Pose ranges (amended
//! 2026-12-28, cure of the falsified ranges): pose landmarks
//! are the model's extrapolated full-body estimate, not
//! in-frame coordinates, so pose X/Y/Z are declared as a
//! sanity envelope, not a frame clamp: X -1..3, Y -1..6,
//! Z -5..5, V 0..1. Hand groups keep the in-frame ranges:
//! X/Y 0..1, Z -2..2. The table below is generated
//! from the executable spec (`facetrack/groups.py` GROUP_SPEC);
//! do not hand-edit channel names or ranges.
//!
//! Refusals are named findings in the tracking.rs idiom:
//! unknown group/channel/gesture and out-of-range values are
//! errors, never panics, and the spec-lane refusal names ride
//! in the messages (`unknown_group_id`, `gesture_none_not_event`,
//! ...). Face-only takes in the original C4 format validate
//! exactly as before: no `groups`/`g`/`gestures` is valid.
//!
//! Baking maps a validated take onto the pack's declared
//! targets (the union of its `trackingSets` ids). The mapping
//! table is explicit: a face id maps to itself (the existing
//! Param* handling), a group channel maps to
//! `{group}/{channel}`, a gesture event maps to
//! `gesture/{hand}/{type}`. Anything present in the take with
//! no declared target is reported by name in the bake report's
//! `unmapped` list — never silently dropped.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::criteria::Finding;
use crate::curves::{CurveSeries, CurveSet};
use crate::packs::pack_str;
use crate::util::jget;

pub const FACEPARAMS_FORMAT: &str = "estate-faceparams/1";
pub const TG_FP_FORMAT: &str = "TG-FP-FORMAT";
pub const TG_FP_TYPE: &str = "TG-FP-TYPE";
pub const TG_FP_RANGE: &str = "TG-FP-RANGE";
pub const TG_FP_UNKNOWN_ID: &str = "TG-FP-UNKNOWN-ID";
pub const TG_FP_UNKNOWN_GROUP: &str = "TG-FP-UNKNOWN-GROUP";
pub const TG_FP_UNKNOWN_CHANNEL: &str = "TG-FP-UNKNOWN-CHANNEL";
pub const TG_FP_UNKNOWN_GESTURE: &str = "TG-FP-UNKNOWN-GESTURE";
pub const TG_FP_GESTURE_NONE: &str = "TG-FP-GESTURE-NONE";
pub const TG_FP_GESTURE_HAND: &str = "TG-FP-GESTURE-HAND";

/// MediaPipe Gesture Recognizer canned categories that are
/// events. `"None"` is a valid recognizer output but never an
/// event; it is refused by name (TG_FP_GESTURE_NONE).
pub const GESTURE_TYPES: &[&str] = &[
    "Closed_Fist",
    "Open_Palm",
    "Pointing_Up",
    "Thumb_Down",
    "Thumb_Up",
    "Victory",
    "ILoveYou",
];

/// One channel row of a group: (channel id, min, max,
/// default).
type ChannelSpec = (&'static str, f64, f64, f64);

/// (group id, [(channel id, min, max, default)]) — generated
/// from `facetrack/groups.py` GROUP_SPEC, the spec of record.
pub const GROUP_SPEC: &[(&str, &[ChannelSpec])] = &[
    (
        "pose",
        &[
            ("Nose_X", -1.0, 3.0, 0.0),
            ("Nose_Y", -1.0, 6.0, 0.0),
            ("Nose_Z", -5.0, 5.0, 0.0),
            ("Nose_V", 0.0, 1.0, 0.0),
            ("LeftEyeInner_X", -1.0, 3.0, 0.0),
            ("LeftEyeInner_Y", -1.0, 6.0, 0.0),
            ("LeftEyeInner_Z", -5.0, 5.0, 0.0),
            ("LeftEyeInner_V", 0.0, 1.0, 0.0),
            ("LeftEye_X", -1.0, 3.0, 0.0),
            ("LeftEye_Y", -1.0, 6.0, 0.0),
            ("LeftEye_Z", -5.0, 5.0, 0.0),
            ("LeftEye_V", 0.0, 1.0, 0.0),
            ("LeftEyeOuter_X", -1.0, 3.0, 0.0),
            ("LeftEyeOuter_Y", -1.0, 6.0, 0.0),
            ("LeftEyeOuter_Z", -5.0, 5.0, 0.0),
            ("LeftEyeOuter_V", 0.0, 1.0, 0.0),
            ("RightEyeInner_X", -1.0, 3.0, 0.0),
            ("RightEyeInner_Y", -1.0, 6.0, 0.0),
            ("RightEyeInner_Z", -5.0, 5.0, 0.0),
            ("RightEyeInner_V", 0.0, 1.0, 0.0),
            ("RightEye_X", -1.0, 3.0, 0.0),
            ("RightEye_Y", -1.0, 6.0, 0.0),
            ("RightEye_Z", -5.0, 5.0, 0.0),
            ("RightEye_V", 0.0, 1.0, 0.0),
            ("RightEyeOuter_X", -1.0, 3.0, 0.0),
            ("RightEyeOuter_Y", -1.0, 6.0, 0.0),
            ("RightEyeOuter_Z", -5.0, 5.0, 0.0),
            ("RightEyeOuter_V", 0.0, 1.0, 0.0),
            ("LeftEar_X", -1.0, 3.0, 0.0),
            ("LeftEar_Y", -1.0, 6.0, 0.0),
            ("LeftEar_Z", -5.0, 5.0, 0.0),
            ("LeftEar_V", 0.0, 1.0, 0.0),
            ("RightEar_X", -1.0, 3.0, 0.0),
            ("RightEar_Y", -1.0, 6.0, 0.0),
            ("RightEar_Z", -5.0, 5.0, 0.0),
            ("RightEar_V", 0.0, 1.0, 0.0),
            ("MouthLeft_X", -1.0, 3.0, 0.0),
            ("MouthLeft_Y", -1.0, 6.0, 0.0),
            ("MouthLeft_Z", -5.0, 5.0, 0.0),
            ("MouthLeft_V", 0.0, 1.0, 0.0),
            ("MouthRight_X", -1.0, 3.0, 0.0),
            ("MouthRight_Y", -1.0, 6.0, 0.0),
            ("MouthRight_Z", -5.0, 5.0, 0.0),
            ("MouthRight_V", 0.0, 1.0, 0.0),
            ("LeftShoulder_X", -1.0, 3.0, 0.0),
            ("LeftShoulder_Y", -1.0, 6.0, 0.0),
            ("LeftShoulder_Z", -5.0, 5.0, 0.0),
            ("LeftShoulder_V", 0.0, 1.0, 0.0),
            ("RightShoulder_X", -1.0, 3.0, 0.0),
            ("RightShoulder_Y", -1.0, 6.0, 0.0),
            ("RightShoulder_Z", -5.0, 5.0, 0.0),
            ("RightShoulder_V", 0.0, 1.0, 0.0),
            ("LeftElbow_X", -1.0, 3.0, 0.0),
            ("LeftElbow_Y", -1.0, 6.0, 0.0),
            ("LeftElbow_Z", -5.0, 5.0, 0.0),
            ("LeftElbow_V", 0.0, 1.0, 0.0),
            ("RightElbow_X", -1.0, 3.0, 0.0),
            ("RightElbow_Y", -1.0, 6.0, 0.0),
            ("RightElbow_Z", -5.0, 5.0, 0.0),
            ("RightElbow_V", 0.0, 1.0, 0.0),
            ("LeftWrist_X", -1.0, 3.0, 0.0),
            ("LeftWrist_Y", -1.0, 6.0, 0.0),
            ("LeftWrist_Z", -5.0, 5.0, 0.0),
            ("LeftWrist_V", 0.0, 1.0, 0.0),
            ("RightWrist_X", -1.0, 3.0, 0.0),
            ("RightWrist_Y", -1.0, 6.0, 0.0),
            ("RightWrist_Z", -5.0, 5.0, 0.0),
            ("RightWrist_V", 0.0, 1.0, 0.0),
            ("LeftPinky_X", -1.0, 3.0, 0.0),
            ("LeftPinky_Y", -1.0, 6.0, 0.0),
            ("LeftPinky_Z", -5.0, 5.0, 0.0),
            ("LeftPinky_V", 0.0, 1.0, 0.0),
            ("RightPinky_X", -1.0, 3.0, 0.0),
            ("RightPinky_Y", -1.0, 6.0, 0.0),
            ("RightPinky_Z", -5.0, 5.0, 0.0),
            ("RightPinky_V", 0.0, 1.0, 0.0),
            ("LeftIndex_X", -1.0, 3.0, 0.0),
            ("LeftIndex_Y", -1.0, 6.0, 0.0),
            ("LeftIndex_Z", -5.0, 5.0, 0.0),
            ("LeftIndex_V", 0.0, 1.0, 0.0),
            ("RightIndex_X", -1.0, 3.0, 0.0),
            ("RightIndex_Y", -1.0, 6.0, 0.0),
            ("RightIndex_Z", -5.0, 5.0, 0.0),
            ("RightIndex_V", 0.0, 1.0, 0.0),
            ("LeftThumb_X", -1.0, 3.0, 0.0),
            ("LeftThumb_Y", -1.0, 6.0, 0.0),
            ("LeftThumb_Z", -5.0, 5.0, 0.0),
            ("LeftThumb_V", 0.0, 1.0, 0.0),
            ("RightThumb_X", -1.0, 3.0, 0.0),
            ("RightThumb_Y", -1.0, 6.0, 0.0),
            ("RightThumb_Z", -5.0, 5.0, 0.0),
            ("RightThumb_V", 0.0, 1.0, 0.0),
            ("LeftHip_X", -1.0, 3.0, 0.0),
            ("LeftHip_Y", -1.0, 6.0, 0.0),
            ("LeftHip_Z", -5.0, 5.0, 0.0),
            ("LeftHip_V", 0.0, 1.0, 0.0),
            ("RightHip_X", -1.0, 3.0, 0.0),
            ("RightHip_Y", -1.0, 6.0, 0.0),
            ("RightHip_Z", -5.0, 5.0, 0.0),
            ("RightHip_V", 0.0, 1.0, 0.0),
            ("LeftKnee_X", -1.0, 3.0, 0.0),
            ("LeftKnee_Y", -1.0, 6.0, 0.0),
            ("LeftKnee_Z", -5.0, 5.0, 0.0),
            ("LeftKnee_V", 0.0, 1.0, 0.0),
            ("RightKnee_X", -1.0, 3.0, 0.0),
            ("RightKnee_Y", -1.0, 6.0, 0.0),
            ("RightKnee_Z", -5.0, 5.0, 0.0),
            ("RightKnee_V", 0.0, 1.0, 0.0),
            ("LeftAnkle_X", -1.0, 3.0, 0.0),
            ("LeftAnkle_Y", -1.0, 6.0, 0.0),
            ("LeftAnkle_Z", -5.0, 5.0, 0.0),
            ("LeftAnkle_V", 0.0, 1.0, 0.0),
            ("RightAnkle_X", -1.0, 3.0, 0.0),
            ("RightAnkle_Y", -1.0, 6.0, 0.0),
            ("RightAnkle_Z", -5.0, 5.0, 0.0),
            ("RightAnkle_V", 0.0, 1.0, 0.0),
            ("LeftHeel_X", -1.0, 3.0, 0.0),
            ("LeftHeel_Y", -1.0, 6.0, 0.0),
            ("LeftHeel_Z", -5.0, 5.0, 0.0),
            ("LeftHeel_V", 0.0, 1.0, 0.0),
            ("RightHeel_X", -1.0, 3.0, 0.0),
            ("RightHeel_Y", -1.0, 6.0, 0.0),
            ("RightHeel_Z", -5.0, 5.0, 0.0),
            ("RightHeel_V", 0.0, 1.0, 0.0),
            ("LeftFootIndex_X", -1.0, 3.0, 0.0),
            ("LeftFootIndex_Y", -1.0, 6.0, 0.0),
            ("LeftFootIndex_Z", -5.0, 5.0, 0.0),
            ("LeftFootIndex_V", 0.0, 1.0, 0.0),
            ("RightFootIndex_X", -1.0, 3.0, 0.0),
            ("RightFootIndex_Y", -1.0, 6.0, 0.0),
            ("RightFootIndex_Z", -5.0, 5.0, 0.0),
            ("RightFootIndex_V", 0.0, 1.0, 0.0),
        ],
    ),
    (
        "hand_left",
        &[
            ("Wrist_X", 0.0, 1.0, 0.0),
            ("Wrist_Y", 0.0, 1.0, 0.0),
            ("Wrist_Z", -2.0, 2.0, 0.0),
            ("ThumbCmc_X", 0.0, 1.0, 0.0),
            ("ThumbCmc_Y", 0.0, 1.0, 0.0),
            ("ThumbCmc_Z", -2.0, 2.0, 0.0),
            ("ThumbMcp_X", 0.0, 1.0, 0.0),
            ("ThumbMcp_Y", 0.0, 1.0, 0.0),
            ("ThumbMcp_Z", -2.0, 2.0, 0.0),
            ("ThumbIp_X", 0.0, 1.0, 0.0),
            ("ThumbIp_Y", 0.0, 1.0, 0.0),
            ("ThumbIp_Z", -2.0, 2.0, 0.0),
            ("ThumbTip_X", 0.0, 1.0, 0.0),
            ("ThumbTip_Y", 0.0, 1.0, 0.0),
            ("ThumbTip_Z", -2.0, 2.0, 0.0),
            ("IndexFingerMcp_X", 0.0, 1.0, 0.0),
            ("IndexFingerMcp_Y", 0.0, 1.0, 0.0),
            ("IndexFingerMcp_Z", -2.0, 2.0, 0.0),
            ("IndexFingerPip_X", 0.0, 1.0, 0.0),
            ("IndexFingerPip_Y", 0.0, 1.0, 0.0),
            ("IndexFingerPip_Z", -2.0, 2.0, 0.0),
            ("IndexFingerDip_X", 0.0, 1.0, 0.0),
            ("IndexFingerDip_Y", 0.0, 1.0, 0.0),
            ("IndexFingerDip_Z", -2.0, 2.0, 0.0),
            ("IndexFingerTip_X", 0.0, 1.0, 0.0),
            ("IndexFingerTip_Y", 0.0, 1.0, 0.0),
            ("IndexFingerTip_Z", -2.0, 2.0, 0.0),
            ("MiddleFingerMcp_X", 0.0, 1.0, 0.0),
            ("MiddleFingerMcp_Y", 0.0, 1.0, 0.0),
            ("MiddleFingerMcp_Z", -2.0, 2.0, 0.0),
            ("MiddleFingerPip_X", 0.0, 1.0, 0.0),
            ("MiddleFingerPip_Y", 0.0, 1.0, 0.0),
            ("MiddleFingerPip_Z", -2.0, 2.0, 0.0),
            ("MiddleFingerDip_X", 0.0, 1.0, 0.0),
            ("MiddleFingerDip_Y", 0.0, 1.0, 0.0),
            ("MiddleFingerDip_Z", -2.0, 2.0, 0.0),
            ("MiddleFingerTip_X", 0.0, 1.0, 0.0),
            ("MiddleFingerTip_Y", 0.0, 1.0, 0.0),
            ("MiddleFingerTip_Z", -2.0, 2.0, 0.0),
            ("RingFingerMcp_X", 0.0, 1.0, 0.0),
            ("RingFingerMcp_Y", 0.0, 1.0, 0.0),
            ("RingFingerMcp_Z", -2.0, 2.0, 0.0),
            ("RingFingerPip_X", 0.0, 1.0, 0.0),
            ("RingFingerPip_Y", 0.0, 1.0, 0.0),
            ("RingFingerPip_Z", -2.0, 2.0, 0.0),
            ("RingFingerDip_X", 0.0, 1.0, 0.0),
            ("RingFingerDip_Y", 0.0, 1.0, 0.0),
            ("RingFingerDip_Z", -2.0, 2.0, 0.0),
            ("RingFingerTip_X", 0.0, 1.0, 0.0),
            ("RingFingerTip_Y", 0.0, 1.0, 0.0),
            ("RingFingerTip_Z", -2.0, 2.0, 0.0),
            ("PinkyMcp_X", 0.0, 1.0, 0.0),
            ("PinkyMcp_Y", 0.0, 1.0, 0.0),
            ("PinkyMcp_Z", -2.0, 2.0, 0.0),
            ("PinkyPip_X", 0.0, 1.0, 0.0),
            ("PinkyPip_Y", 0.0, 1.0, 0.0),
            ("PinkyPip_Z", -2.0, 2.0, 0.0),
            ("PinkyDip_X", 0.0, 1.0, 0.0),
            ("PinkyDip_Y", 0.0, 1.0, 0.0),
            ("PinkyDip_Z", -2.0, 2.0, 0.0),
            ("PinkyTip_X", 0.0, 1.0, 0.0),
            ("PinkyTip_Y", 0.0, 1.0, 0.0),
            ("PinkyTip_Z", -2.0, 2.0, 0.0),
        ],
    ),
    (
        "hand_right",
        &[
            ("Wrist_X", 0.0, 1.0, 0.0),
            ("Wrist_Y", 0.0, 1.0, 0.0),
            ("Wrist_Z", -2.0, 2.0, 0.0),
            ("ThumbCmc_X", 0.0, 1.0, 0.0),
            ("ThumbCmc_Y", 0.0, 1.0, 0.0),
            ("ThumbCmc_Z", -2.0, 2.0, 0.0),
            ("ThumbMcp_X", 0.0, 1.0, 0.0),
            ("ThumbMcp_Y", 0.0, 1.0, 0.0),
            ("ThumbMcp_Z", -2.0, 2.0, 0.0),
            ("ThumbIp_X", 0.0, 1.0, 0.0),
            ("ThumbIp_Y", 0.0, 1.0, 0.0),
            ("ThumbIp_Z", -2.0, 2.0, 0.0),
            ("ThumbTip_X", 0.0, 1.0, 0.0),
            ("ThumbTip_Y", 0.0, 1.0, 0.0),
            ("ThumbTip_Z", -2.0, 2.0, 0.0),
            ("IndexFingerMcp_X", 0.0, 1.0, 0.0),
            ("IndexFingerMcp_Y", 0.0, 1.0, 0.0),
            ("IndexFingerMcp_Z", -2.0, 2.0, 0.0),
            ("IndexFingerPip_X", 0.0, 1.0, 0.0),
            ("IndexFingerPip_Y", 0.0, 1.0, 0.0),
            ("IndexFingerPip_Z", -2.0, 2.0, 0.0),
            ("IndexFingerDip_X", 0.0, 1.0, 0.0),
            ("IndexFingerDip_Y", 0.0, 1.0, 0.0),
            ("IndexFingerDip_Z", -2.0, 2.0, 0.0),
            ("IndexFingerTip_X", 0.0, 1.0, 0.0),
            ("IndexFingerTip_Y", 0.0, 1.0, 0.0),
            ("IndexFingerTip_Z", -2.0, 2.0, 0.0),
            ("MiddleFingerMcp_X", 0.0, 1.0, 0.0),
            ("MiddleFingerMcp_Y", 0.0, 1.0, 0.0),
            ("MiddleFingerMcp_Z", -2.0, 2.0, 0.0),
            ("MiddleFingerPip_X", 0.0, 1.0, 0.0),
            ("MiddleFingerPip_Y", 0.0, 1.0, 0.0),
            ("MiddleFingerPip_Z", -2.0, 2.0, 0.0),
            ("MiddleFingerDip_X", 0.0, 1.0, 0.0),
            ("MiddleFingerDip_Y", 0.0, 1.0, 0.0),
            ("MiddleFingerDip_Z", -2.0, 2.0, 0.0),
            ("MiddleFingerTip_X", 0.0, 1.0, 0.0),
            ("MiddleFingerTip_Y", 0.0, 1.0, 0.0),
            ("MiddleFingerTip_Z", -2.0, 2.0, 0.0),
            ("RingFingerMcp_X", 0.0, 1.0, 0.0),
            ("RingFingerMcp_Y", 0.0, 1.0, 0.0),
            ("RingFingerMcp_Z", -2.0, 2.0, 0.0),
            ("RingFingerPip_X", 0.0, 1.0, 0.0),
            ("RingFingerPip_Y", 0.0, 1.0, 0.0),
            ("RingFingerPip_Z", -2.0, 2.0, 0.0),
            ("RingFingerDip_X", 0.0, 1.0, 0.0),
            ("RingFingerDip_Y", 0.0, 1.0, 0.0),
            ("RingFingerDip_Z", -2.0, 2.0, 0.0),
            ("RingFingerTip_X", 0.0, 1.0, 0.0),
            ("RingFingerTip_Y", 0.0, 1.0, 0.0),
            ("RingFingerTip_Z", -2.0, 2.0, 0.0),
            ("PinkyMcp_X", 0.0, 1.0, 0.0),
            ("PinkyMcp_Y", 0.0, 1.0, 0.0),
            ("PinkyMcp_Z", -2.0, 2.0, 0.0),
            ("PinkyPip_X", 0.0, 1.0, 0.0),
            ("PinkyPip_Y", 0.0, 1.0, 0.0),
            ("PinkyPip_Z", -2.0, 2.0, 0.0),
            ("PinkyDip_X", 0.0, 1.0, 0.0),
            ("PinkyDip_Y", 0.0, 1.0, 0.0),
            ("PinkyDip_Z", -2.0, 2.0, 0.0),
            ("PinkyTip_X", 0.0, 1.0, 0.0),
            ("PinkyTip_Y", 0.0, 1.0, 0.0),
            ("PinkyTip_Z", -2.0, 2.0, 0.0),
        ],
    ),
];

fn canonical_group(id: &str) -> Option<&'static [(&'static str, f64, f64, f64)]> {
    GROUP_SPEC.iter().find(|(g, _)| *g == id).map(|(_, c)| *c)
}

fn canonical_channel(group: &str, channel: &str) -> Option<(f64, f64, f64)> {
    canonical_group(group)?
        .iter()
        .find(|(c, _, _, _)| *c == channel)
        .map(|(_, lo, hi, d)| (*lo, *hi, *d))
}

/// The header `groups` declaration for the groups of record,
/// as a JSON value (fixture and consumer use).
pub fn canonical_groups() -> Value {
    Value::Array(
        GROUP_SPEC
            .iter()
            .map(|(id, channels)| {
                json!({
                    "channels": channels.iter().map(|(cid, lo, hi, d)| {
                        json!({"default": d, "id": cid, "max": hi, "min": lo})
                    }).collect::<Vec<_>>(),
                    "id": id,
                })
            })
            .collect(),
    )
}

/// One parsed take: the header document and the frame
/// documents, in stream order, values untouched.
#[derive(Debug, Clone)]
pub struct FaceTake {
    pub header: Value,
    pub frames: Vec<Value>,
}

#[derive(Debug, Clone, Copy)]
struct Range {
    min: f64,
    max: f64,
}

fn err(code: &'static str, subject: String, message: String) -> Finding {
    Finding::new(code, "error", subject, message)
}

fn num_str(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// Reads and validates one JSONL take. Returns the take only
/// when there are no error findings; refusals come back as
/// named findings either way.
pub fn read_face_take(text: &str) -> (Option<FaceTake>, Vec<Finding>) {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let Some(first) = lines.next() else {
        return (
            None,
            vec![err(
                TG_FP_TYPE,
                "take".into(),
                "take carries no header line".into(),
            )],
        );
    };
    let header: Value = match serde_json::from_str(first) {
        Ok(v) => v,
        Err(e) => {
            return (
                None,
                vec![err(
                    TG_FP_TYPE,
                    "header".into(),
                    format!("header line is not JSON: {e}"),
                )],
            );
        }
    };
    let mut frames = Vec::new();
    let mut findings = Vec::new();
    for (i, line) in lines.enumerate() {
        match serde_json::from_str::<Value>(line) {
            Ok(v) => frames.push(v),
            Err(e) => findings.push(err(
                TG_FP_TYPE,
                format!("frames[{i}]"),
                format!("frame line is not JSON: {e}"),
            )),
        }
    }
    if !findings.is_empty() {
        return (None, findings);
    }
    let take = FaceTake { header, frames };
    let findings = validate_face_take(&take);
    if findings.iter().any(|f| f.severity == "error") {
        (None, findings)
    } else {
        (Some(take), findings)
    }
}

/// Validates a parsed take against its own header and the
/// groups of record.
pub fn validate_face_take(take: &FaceTake) -> Vec<Finding> {
    let mut findings = Vec::new();
    let header = &take.header;
    if !header.is_object() {
        findings.push(err(
            TG_FP_TYPE,
            "header".into(),
            "header document is not a JSON object".into(),
        ));
        return findings;
    }
    if pack_str(header, "format") != FACEPARAMS_FORMAT {
        findings.push(err(
            TG_FP_FORMAT,
            "header.format".into(),
            format!("format is not '{FACEPARAMS_FORMAT}'"),
        ));
        return findings;
    }
    // Flat face set, declared by the header itself.
    let mut face_ranges: BTreeMap<String, Range> = BTreeMap::new();
    if let Some(params) = jget(header, "params").as_array() {
        for p in params {
            let id = pack_str(p, "id");
            if !id.is_empty() {
                face_ranges.insert(
                    id,
                    Range {
                        min: jget(p, "min").as_f64().unwrap_or(0.0),
                        max: jget(p, "max").as_f64().unwrap_or(1.0),
                    },
                );
            }
        }
    }
    // Groups: the header must declare only groups/channels of
    // record; frames are then checked against the declaration.
    let mut groups: BTreeMap<String, BTreeMap<String, Range>> = BTreeMap::new();
    if let Some(declared) = jget(header, "groups").as_array() {
        for g in declared {
            let gid = pack_str(g, "id");
            if canonical_group(&gid).is_none() {
                findings.push(err(
                    TG_FP_UNKNOWN_GROUP,
                    "header.groups".into(),
                    format!("unknown_group_id: {gid}"),
                ));
                continue;
            }
            let mut chans = BTreeMap::new();
            if let Some(list) = jget(g, "channels").as_array() {
                for c in list {
                    let cid = pack_str(c, "id");
                    match canonical_channel(&gid, &cid) {
                        None => findings.push(err(
                            TG_FP_UNKNOWN_CHANNEL,
                            format!("header.groups.{gid}"),
                            format!("unknown_group_channel: {gid}/{cid}"),
                        )),
                        Some((lo, hi, _)) => {
                            chans.insert(
                                cid,
                                Range {
                                    min: jget(c, "min").as_f64().unwrap_or(lo),
                                    max: jget(c, "max").as_f64().unwrap_or(hi),
                                },
                            );
                        }
                    }
                }
            }
            groups.insert(gid, chans);
        }
    }
    for (i, frame) in take.frames.iter().enumerate() {
        let at = format!("frames[{i}]");
        if let Some(p) = jget(frame, "p").as_object() {
            for (id, v) in p {
                match face_ranges.get(id) {
                    None => findings.push(err(
                        TG_FP_UNKNOWN_ID,
                        format!("{at}.p.{id}"),
                        format!("face parameter '{id}' is not declared in the header params"),
                    )),
                    Some(r) => check_value(
                        &mut findings,
                        v,
                        r,
                        &format!("{at}.p.{id}"),
                        &format!("param_out_of_range: {id}"),
                    ),
                }
            }
        }
        if let Some(g) = jget(frame, "g").as_object() {
            for (gid, block) in g {
                let Some(chans) = groups.get(gid) else {
                    findings.push(err(
                        TG_FP_UNKNOWN_GROUP,
                        format!("{at}.g.{gid}"),
                        format!("unknown_group_id: {gid}"),
                    ));
                    continue;
                };
                let Some(block) = block.as_object() else {
                    findings.push(err(
                        TG_FP_TYPE,
                        format!("{at}.g.{gid}"),
                        format!("group block '{gid}' is not a JSON object"),
                    ));
                    continue;
                };
                for (cid, v) in block {
                    match chans.get(cid) {
                        None => findings.push(err(
                            TG_FP_UNKNOWN_CHANNEL,
                            format!("{at}.g.{gid}.{cid}"),
                            format!("unknown_group_channel: {gid}/{cid}"),
                        )),
                        Some(r) => check_value(
                            &mut findings,
                            v,
                            r,
                            &format!("{at}.g.{gid}.{cid}"),
                            &format!("group_channel_out_of_range: {gid}/{cid}"),
                        ),
                    }
                }
            }
        }
        if let Some(events) = jget(frame, "gestures").as_array() {
            for (j, ev) in events.iter().enumerate() {
                let eat = format!("{at}.gestures[{j}]");
                let ty = pack_str(ev, "type");
                if ty == "None" {
                    findings.push(err(
                        TG_FP_GESTURE_NONE,
                        eat.clone(),
                        "gesture_none_not_event: 'None'".into(),
                    ));
                    continue;
                }
                if !GESTURE_TYPES.contains(&ty.as_str()) {
                    findings.push(err(
                        TG_FP_UNKNOWN_GESTURE,
                        eat.clone(),
                        format!("unknown_gesture_type: {ty:?}"),
                    ));
                    continue;
                }
                let hand = pack_str(ev, "hand");
                if hand != "L" && hand != "R" {
                    findings.push(err(
                        TG_FP_GESTURE_HAND,
                        eat.clone(),
                        format!("gesture_unknown_hand: {hand:?}"),
                    ));
                }
                if let Some(score) = jget(ev, "score").as_f64() {
                    if !(0.0..=1.0).contains(&score) {
                        findings.push(err(
                            TG_FP_RANGE,
                            eat,
                            format!("gesture_score_out_of_range: {}", num_str(score)),
                        ));
                    }
                }
            }
        }
    }
    findings
}

fn check_value(findings: &mut Vec<Finding>, v: &Value, r: &Range, subject: &str, range_name: &str) {
    let Some(value) = v.as_f64() else {
        findings.push(err(
            TG_FP_TYPE,
            subject.into(),
            "value is not a number".into(),
        ));
        return;
    };
    if !value.is_finite() || value < r.min || value > r.max {
        findings.push(err(
            TG_FP_RANGE,
            subject.into(),
            format!(
                "{range_name}={} is outside the declared range [{}, {}]",
                num_str(value),
                num_str(r.min),
                num_str(r.max)
            ),
        ));
    }
}

/// The explicit mapping table: face id -> itself, group
/// channel -> `{group}/{channel}`, gesture -> `gesture/{hand}/{type}`.
pub fn group_target(group: &str, channel: &str) -> String {
    format!("{group}/{channel}")
}

/// The gesture mapping target for one event.
pub fn gesture_target(hand: &str, ty: &str) -> String {
    format!("gesture/{hand}/{ty}")
}

/// One bake outcome: the mapped curves plus the report lists.
/// `unmapped` names every channel/event present in the take
/// that has no declared target in the pack.
#[derive(Debug, Clone)]
pub struct FaceBake {
    pub curves: CurveSet,
    pub mapped: Vec<String>,
    pub unmapped: Vec<String>,
    pub gestures: Vec<Value>,
    pub gestures_unmapped: Vec<Value>,
}

/// The bake report document (`torogao-faceparams-bake/1`).
pub fn face_bake_report(bake: &FaceBake) -> Value {
    json!({
        "format": "torogao-faceparams-bake/1",
        "gestures": bake.gestures,
        "gestures_unmapped": bake.gestures_unmapped,
        "mapped": bake.mapped,
        "series": bake.curves.series.len(),
        "unmapped": bake.unmapped,
    })
}

fn declared_targets(pack: &Value) -> BTreeMap<String, Range> {
    let mut out = BTreeMap::new();
    if let Some(sets) = jget(pack, "trackingSets").as_array() {
        for set in sets {
            for (id, r) in crate::tracking::tracking_ranges(set) {
                out.insert(
                    id,
                    Range {
                        min: r.min,
                        max: r.max,
                    },
                );
            }
        }
    }
    out
}

fn sample_points(points: &[(f64, f64)], t: f64) -> f64 {
    // Linear between present samples, hold at the ends — the
    // tracking.rs bake semantics, over present frames only.
    let mut prev: Option<(f64, f64)> = None;
    for &(ft, v) in points {
        if ft >= t {
            return match prev {
                None => v,
                Some((pt, pv)) if ft > pt => pv + (v - pv) * ((t - pt) / (ft - pt)),
                Some((_, pv)) => pv,
            };
        }
        prev = Some((ft, v));
    }
    prev.map(|(_, v)| v).unwrap_or(0.0)
}

/// Bakes a validated take toward the pack's declared targets.
/// Callers validate first (read_face_take); channels with no
/// declared target are reported, not baked.
pub fn bake_face_take(take: &FaceTake, pack: &Value, fps: i32) -> FaceBake {
    let targets = declared_targets(pack);
    let fps = if fps > 0 { fps } else { 60 };
    let last_t = take
        .frames
        .iter()
        .filter_map(|f| jget(f, "t").as_f64())
        .fold(0.0f64, f64::max);
    let steps = ((last_t * f64::from(fps)).round() as usize)
        .saturating_add(1)
        .max(1);
    let mut curves = CurveSet::new("faceparams-bake", 1.0 / f64::from(fps));
    let mut mapped: Vec<String> = Vec::new();
    let mut unmapped: Vec<String> = Vec::new();

    // Collect present channels: name -> [(t, value)] in order.
    let mut face: BTreeMap<String, Vec<(f64, f64)>> = BTreeMap::new();
    let mut group: BTreeMap<String, Vec<(f64, f64)>> = BTreeMap::new();
    for frame in &take.frames {
        let t = jget(frame, "t").as_f64().unwrap_or(0.0);
        if let Some(p) = jget(frame, "p").as_object() {
            for (id, v) in p {
                if let Some(v) = v.as_f64() {
                    face.entry(id.clone()).or_default().push((t, v));
                }
            }
        }
        if let Some(g) = jget(frame, "g").as_object() {
            for (gid, block) in g {
                if let Some(block) = block.as_object() {
                    for (cid, v) in block {
                        if let Some(v) = v.as_f64() {
                            group
                                .entry(group_target(gid, cid))
                                .or_default()
                                .push((t, v));
                        }
                    }
                }
            }
        }
    }
    for (name, points) in face.iter().chain(group.iter()) {
        if targets.contains_key(name) {
            let values: Vec<f64> = (0..steps)
                .map(|s| {
                    f64::from(sample_points(points, f64::from(s as i32) / f64::from(fps)) as f32)
                })
                .collect();
            curves.series.push(CurveSeries {
                axis: 0,
                parameter: name.clone(),
                values,
            });
            mapped.push(name.clone());
        } else {
            unmapped.push(name.clone());
        }
    }
    let mut gestures = Vec::new();
    let mut gestures_unmapped = Vec::new();
    for frame in &take.frames {
        if let Some(events) = jget(frame, "gestures").as_array() {
            for ev in events {
                let target = gesture_target(&pack_str(ev, "hand"), &pack_str(ev, "type"));
                let mut row = ev.clone();
                row["target"] = json!(target);
                if targets.contains_key(&target) {
                    gestures.push(row);
                } else {
                    gestures_unmapped.push(row);
                }
            }
        }
    }
    FaceBake {
        curves,
        mapped,
        unmapped,
        gestures,
        gestures_unmapped,
    }
}
