//! Scene-system prop citizens (G-P0 DESIGN section 4.6,
//! section 7): a placed prop with placement identity, a
//! grip-bound state, and `sway`-channel evaluation on a
//! deterministic frame clock — the motion-clip discipline: an
//! evaluated frame is a pure function of the record and the
//! frame index, all arithmetic f64.
//!
//! G-P1 evaluates `sway` only. A channel activation naming a
//! channel the record does not declare refuses at scene load
//! (`PRP-CHANNEL`) — there is no ambient prop behaviour. A
//! declared `driven` / `constraint` / `deform` channel is
//! likewise refused at activation time in this tranche: its
//! evaluation is G-P2's work, and the refusal says so.

use serde_json::Value;

use crate::canon::freeze_hex;
use crate::refusal::{R, Refusal};
use crate::resolve::GripBinding;
use crate::validate::{as_arr, as_obj, figure_value, req, validate_record};

/// The largest frame index the sway evaluator accepts. The
/// clock is frame-indexed; hosts wrap by their own policy
/// before calling, as with the motion-clip evaluator.
pub const FRAME_MAX: u64 = 1_000_000;

/// A placed prop's grip state.
#[derive(Debug, Clone, PartialEq)]
pub enum GripState {
    /// Bound to puppet grip anchors via a [`GripBinding`].
    Bound,
    /// Placed in the scene, held by no one (a fixture).
    FixturePlaced,
    /// A gripless prop resting in the scene.
    Unheld,
}

/// Evaluated sway parameters, read from the record's sway
/// channel at placement time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SwayParams {
    /// Oscillation period, in frames.
    pub period_frames: f64,
    /// Peak angle, in radians.
    pub amplitude_rad: f64,
    /// Per-frame damping multiplier in [0, 1].
    pub damping: f64,
    /// Phase offset, in radians.
    pub phase_rad: f64,
}

/// One scene citizen: a prop record placed in a scene.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedProp {
    /// The placement's record-local id (the name refusals cite).
    pub placement_id: String,
    /// The placed record's id.
    pub record_id: String,
    /// The placed record's freeze hash.
    pub record_freeze: String,
    /// The placed record's class.
    pub class: String,
    /// Grip state at placement.
    pub grip_state: GripState,
    /// The active sway channel's parameters, when a sway
    /// channel was activated at placement.
    pub sway: Option<SwayParams>,
}

/// Places a prop record in a scene.
///
/// `grip` must be supplied when the record declares grips
/// (the binding is the placement's grip state); a gripped
/// record placed without a binding refuses
/// `PRP-GRIP-ANCHOR`. `active_channels` names the channels
/// the scene activates: each must be declared in the record
/// and be a `sway` channel, else `PRP-CHANNEL` refuses the
/// placement. At most one sway channel may be active per prop
/// in this tranche.
pub fn place_prop(
    record: &Value,
    placement_id: &str,
    grip: Option<&GripBinding>,
    active_channels: &[&str],
) -> R<PlacedProp> {
    validate_record(record)?;
    let map = as_obj(record, "record")?;
    let grips = as_arr(req(map, "grips", "record")?, "grips")?;
    let class = map
        .get("class")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let grip_state = if !grips.is_empty() {
        match grip {
            Some(binding)
                if binding.record_id == map.get("id").and_then(Value::as_str).unwrap_or("") =>
            {
                GripState::Bound
            }
            Some(_) => {
                return Err(Refusal::new(
                    "PRP-GRIP-ANCHOR",
                    format!(
                        "placement `{placement_id}`: the supplied grip binding is \
                         for a different record"
                    ),
                ));
            }
            None => {
                return Err(Refusal::new(
                    "PRP-GRIP-ANCHOR",
                    format!(
                        "placement `{placement_id}`: the record declares grips \
                         but no grip binding was supplied; a gripped prop is \
                         never placed approximately"
                    ),
                ));
            }
        }
    } else if class == "fixture" {
        GripState::FixturePlaced
    } else {
        GripState::Unheld
    };
    let mut sway: Option<SwayParams> = None;
    for channel_id in active_channels {
        let params = activate_channel(map, channel_id, placement_id)?;
        if sway.is_some() {
            return Err(Refusal::new(
                "PRP-CHANNEL",
                format!(
                    "placement `{placement_id}`: more than one active sway \
                     channel per prop is outside G-P1's scope"
                ),
            ));
        }
        sway = Some(params);
    }
    Ok(PlacedProp {
        placement_id: placement_id.to_string(),
        record_id: map
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        record_freeze: freeze_hex(record),
        class,
        grip_state,
        sway,
    })
}

fn activate_channel(
    record_map: &serde_json::Map<String, Value>,
    channel_id: &str,
    placement_id: &str,
) -> R<SwayParams> {
    let channels = as_arr(req(record_map, "channels", "record")?, "channels")?;
    for channel in channels {
        let channel = as_obj(channel, "channel")?;
        if channel.get("id").and_then(Value::as_str) != Some(channel_id) {
            continue;
        }
        let kind = channel.get("kind").and_then(Value::as_str).unwrap_or("");
        if kind != "sway" {
            return Err(Refusal::new(
                "PRP-CHANNEL",
                format!(
                    "placement `{placement_id}`: channel `{channel_id}` is a \
                     declared `{kind}` channel; G-P1 evaluates sway only and \
                     its evaluation is G-P2's work"
                ),
            ));
        }
        let figure = |key: &str| -> R<f64> {
            channel.get(key).and_then(figure_value).ok_or_else(|| {
                Refusal::new(
                    "PRP-CHANNEL",
                    format!("channel `{channel_id}`: sway figure `{key}` has no value"),
                )
            })
        };
        return Ok(SwayParams {
            period_frames: figure("period_frames")?,
            amplitude_rad: figure("amplitude_rad")?,
            damping: figure("damping")?,
            phase_rad: channel
                .get("phase_rad")
                .and_then(figure_value)
                .unwrap_or(0.0),
        });
    }
    Err(Refusal::new(
        "PRP-CHANNEL",
        format!(
            "placement `{placement_id}`: channel `{channel_id}` is not declared \
             in the record; a channel not in the record does not exist at \
             runtime"
        ),
    ))
}

/// The sway angle of a placed prop at one frame: a pure
/// function of the frame index. Zero for a prop with no
/// active sway channel. Whole-object pendulum motion bound
/// at the grip — the silhouette moves, it is never redrawn
/// (DESIGN section 3, D-3).
pub fn sway_angle(prop: &PlacedProp, frame: u64) -> f64 {
    let Some(sway) = prop.sway else {
        return 0.0;
    };
    assert!(frame <= FRAME_MAX, "frame beyond the evaluator's bound");
    let phase = std::f64::consts::TAU * (frame as f64) / sway.period_frames + sway.phase_rad;
    sway.amplitude_rad * phase.sin() * sway.damping.powi(frame as i32)
}

/// A deterministic trace of a scene's sway evaluation over
/// `frames` frames, as a canonical document; its freeze hash
/// is the trace identity the twin-run gate compares.
pub fn trace_document(props: &[PlacedProp], frames: u64) -> R<Value> {
    if frames > FRAME_MAX {
        return Err(Refusal::new(
            "PRP-CHANNEL",
            format!("trace of {frames} frames exceeds the {FRAME_MAX}-frame bound"),
        ));
    }
    let mut prop_docs: Vec<Value> = Vec::new();
    for prop in props {
        let mut angles: Vec<Value> = Vec::new();
        for frame in 0..frames {
            let angle = sway_angle(prop, frame);
            angles.push(
                serde_json::Number::from_f64(angle)
                    .map(Value::Number)
                    .ok_or_else(|| {
                        Refusal::new("PRP-CHANNEL", "sway evaluation produced a non-finite angle")
                    })?,
            );
        }
        prop_docs.push(serde_json::json!({
            "placement_id": prop.placement_id,
            "record_id": prop.record_id,
            "angles": angles,
        }));
    }
    Ok(serde_json::json!({
        "format": "prop-sway-trace/1",
        "frames": frames,
        "props": prop_docs,
    }))
}

/// The freeze hash of a scene's sway trace over `frames`
/// frames.
pub fn trace_hash(props: &[PlacedProp], frames: u64) -> R<String> {
    Ok(freeze_hex(&trace_document(props, frames)?))
}
