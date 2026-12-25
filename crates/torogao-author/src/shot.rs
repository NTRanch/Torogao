//! The shot-planning family: one verb, `shot.define`,
//! through the same `decide()` → apply → op-log path as every
//! other family.
//!
//! A shot is the planning record the execution steps (segment,
//! motion, viseme) consume: its route, its key poses, and the
//! hold spans that tile its frames. The gate validates the
//! route by name (an uncarried route refuses as
//! `NoRouteForShot`), the hold arithmetic (the spans tile the
//! shot's frame count exactly — checked arithmetically, never
//! by eye), and the identity reference every shot must carry:
//! a shot's drawings are regenerated from its identity source,
//! never derived from a previous shot's output, so a shot
//! without one is not definable.
//!
//! Production workflow adapted from anime-studio by seeconever
//! (MIT) — see the intake spec (SPEC.md §1/§3/§4) for the
//! mechanism's provenance.

use serde::Deserialize;

use crate::decide::{Verdict, check_id};
use crate::limits;
use crate::model::{HoldSpan, KeyKind, KeyPose, MotionRoute, Project, Shot};
use crate::op::Op;
use crate::refusal::{Refusal, RefusalClass, refuse};

/// The family's one verb.
pub const SHOT_DEFINE_VERB: &str = "shot.define";

/// Frames per second shots are authored at (the production
/// spec's rate; a production's own fps lives with the spine
/// that owns productions, and shots are planned at 24).
pub const SHOT_FPS: u32 = 24;

/// One shot-family manifest row.
#[derive(Clone, Copy, Debug)]
pub struct ShotVerbSpec {
    /// Canonical verb name.
    pub name: &'static str,
    /// True when the verb changes `project.ron`.
    pub mutating: bool,
}

/// The manifest row for a shot-family verb name.
pub fn shot_verb_spec(name: &str) -> Option<ShotVerbSpec> {
    match name {
        SHOT_DEFINE_VERB => Some(ShotVerbSpec {
            name: SHOT_DEFINE_VERB,
            mutating: true,
        }),
        _ => None,
    }
}

/// Parses a shot-family verb and its JSON inputs.
pub fn parse_shot_op(verb: &str, inputs: &serde_json::Value) -> Result<Op, Refusal> {
    match verb {
        SHOT_DEFINE_VERB => {
            let inputs: ShotDefineInput =
                serde_json::from_value(inputs.clone()).or_else(|err| {
                    refuse(
                        RefusalClass::Malformed,
                        format!("inputs for '{verb}' do not match its schema: {err}"),
                    )
                })?;
            Ok(Op::ShotDefine(inputs))
        }
        other => refuse(
            RefusalClass::UnknownKind,
            format!("verb '{other}' is not in the shot manifest"),
        ),
    }
}

// ---- inputs ------------------------------------------------------

/// One key pose in verb inputs.
#[derive(Clone, Debug, Deserialize, PartialEq, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct KeyPoseInput {
    /// The pose's kind label (`first`, `extreme`, `last`).
    pub kind: String,
    /// The drawing artefact the pose is read from.
    pub drawing_ref: String,
}

/// One hold span in verb inputs.
#[derive(Clone, Debug, Deserialize, PartialEq, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct HoldSpanInput {
    /// The drawing held.
    pub drawing: u32,
    /// The frame the hold starts at.
    pub from_frame: u32,
    /// The hold's length in frames (≥ 1).
    pub frames: u32,
}

/// Inputs of `shot.define`.
#[derive(Clone, Debug, Deserialize, PartialEq, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct ShotDefineInput {
    /// Stable id.
    pub id: String,
    /// Shot length in seconds; at 24 fps it must name a whole
    /// frame count.
    pub seconds: f64,
    /// Shot size label (e.g. `close-up`).
    pub size: String,
    /// Camera label (e.g. `slow push-in`).
    pub camera: String,
    /// What is new in this shot (the novelty note).
    pub novelty: String,
    /// The motion route label (`layered_code`, `spec_timeline`,
    /// `stage_3d`).
    pub route: String,
    /// The identity source this shot's drawings regenerate
    /// from (an id: a character or identity-block record in the
    /// owning production).
    pub identity_ref: String,
    /// Key poses (first / extreme / last), each kind at most
    /// once.
    #[serde(default)]
    pub keys: Vec<KeyPoseInput>,
    /// Hold spans tiling the shot's frames from frame 0.
    pub holds: Vec<HoldSpanInput>,
}

// ---- the HIT_34 preset --------------------------------------------
//
// The canonical hit (intake spec §4): wind-up 8, smear 1,
// impact 2, freeze 6, debris+settle 17 — 34 frames. The
// segments are named so a shot can declare the anatomy; the
// spans hand each segment its own drawing, in order.

/// The HIT_34 segments: (name, frames), in order.
pub const HIT_34_SEGMENTS: [(&str, u32); 5] = [
    ("wind_up", 8),
    ("smear", 1),
    ("impact", 2),
    ("freeze", 6),
    ("settle", 17),
];

/// The HIT_34 total frame count.
pub const HIT_34_FRAMES: u32 = 34;

/// The HIT_34 hold spans: one drawing per segment, tiling
/// frames 0..34.
pub fn hit_34_holds() -> Vec<HoldSpan> {
    let mut spans = Vec::with_capacity(HIT_34_SEGMENTS.len());
    let mut from_frame = 0;
    for (drawing, (_, frames)) in HIT_34_SEGMENTS.iter().enumerate() {
        spans.push(HoldSpan {
            drawing: u32::try_from(drawing).expect("segment count fits u32"),
            from_frame,
            frames: *frames,
        });
        from_frame += frames;
    }
    debug_assert_eq!(from_frame, HIT_34_FRAMES);
    spans
}

// ---- record builders ----------------------------------------------

fn key_record(inputs: &KeyPoseInput, kind: KeyKind) -> KeyPose {
    KeyPose {
        kind,
        drawing_ref: inputs.drawing_ref.clone(),
    }
}

fn hold_record(inputs: &HoldSpanInput) -> HoldSpan {
    HoldSpan {
        drawing: inputs.drawing,
        from_frame: inputs.from_frame,
        frames: inputs.frames,
    }
}

/// The frame count a shot length names at 24 fps, when it
/// names a whole one.
pub fn frames_for_seconds(seconds: f64) -> Option<u32> {
    if !seconds.is_finite() || seconds <= 0.0 {
        return None;
    }
    let frames = seconds * f64::from(SHOT_FPS);
    if frames.fract() != 0.0 || frames > f64::from(limits::SHOT_FRAMES_MAX) {
        return None;
    }
    u32::try_from(frames as i64)
        .ok()
        .filter(|count| *count >= 1)
}

/// The canonical shot record for these inputs. Callers are
/// decide()-admitted inputs (see `decide_shot`); the route
/// label and frame count are resolved there and re-resolved
/// here identically.
pub fn shot_record(inputs: &ShotDefineInput) -> Shot {
    let route = MotionRoute::from_label(&inputs.route).expect("decide admitted the route");
    let frames = frames_for_seconds(inputs.seconds).expect("decide admitted the length");
    let mut keys: Vec<KeyPose> = inputs
        .keys
        .iter()
        .map(|key| {
            let kind = KeyKind::from_label(&key.kind).expect("decide admitted the kind");
            key_record(key, kind)
        })
        .collect();
    keys.sort_by_key(|key| key.kind.rank());
    Shot {
        id: inputs.id.clone(),
        seconds: inputs.seconds,
        frames,
        size: inputs.size.clone(),
        camera: inputs.camera.clone(),
        novelty: inputs.novelty.clone(),
        route,
        identity_ref: inputs.identity_ref.clone(),
        keys,
        holds: inputs.holds.iter().map(hold_record).collect(),
    }
}

/// The inputs that rebuild this shot (validation sweep).
pub fn shot_inputs(record: &Shot) -> ShotDefineInput {
    ShotDefineInput {
        id: record.id.clone(),
        seconds: record.seconds,
        size: record.size.clone(),
        camera: record.camera.clone(),
        novelty: record.novelty.clone(),
        route: record.route.label().to_string(),
        identity_ref: record.identity_ref.clone(),
        keys: record
            .keys
            .iter()
            .map(|key| KeyPoseInput {
                kind: key.kind.label().to_string(),
                drawing_ref: key.drawing_ref.clone(),
            })
            .collect(),
        holds: record
            .holds
            .iter()
            .map(|span| HoldSpanInput {
                drawing: span.drawing,
                from_frame: span.from_frame,
                frames: span.frames,
            })
            .collect(),
    }
}

// ---- decide --------------------------------------------------------

fn check_label(value: &str, what: &str) -> Result<(), Refusal> {
    if value.is_empty()
        || value.len() > limits::PROVENANCE_TEXT_BYTES_MAX
        || value.chars().any(char::is_control)
    {
        return refuse(
            RefusalClass::Malformed,
            format!(
                "shot {what} must be a usable label (1..={} bytes, no control characters)",
                limits::PROVENANCE_TEXT_BYTES_MAX
            ),
        );
    }
    Ok(())
}

/// Decide the `shot.define` op against the project.
pub fn decide_shot(project: &Project, op: &Op) -> Result<Verdict, Refusal> {
    let Op::ShotDefine(inputs) = op else {
        unreachable!("decide_shot called with {}", op.verb())
    };
    check_id(&inputs.id, "id")?;
    check_id(&inputs.identity_ref, "identity_ref")?;
    check_label(&inputs.size, "size")?;
    check_label(&inputs.camera, "camera")?;
    check_label(&inputs.novelty, "novelty")?;
    if MotionRoute::from_label(&inputs.route).is_none() {
        return refuse(
            RefusalClass::UnknownKind,
            format!(
                "shot '{}' names route '{}', which no estate route can carry (NoRouteForShot): \
                 routes are layered_code, spec_timeline, stage_3d — cut the shot or re-stage it",
                inputs.id, inputs.route
            ),
        );
    }
    let Some(frames) = frames_for_seconds(inputs.seconds) else {
        return refuse(
            RefusalClass::Range,
            format!(
                "shot length {} s does not name a whole frame count at {SHOT_FPS} fps within 1..={}",
                inputs.seconds,
                limits::SHOT_FRAMES_MAX
            ),
        );
    };
    let mut seen_kinds: Vec<KeyKind> = Vec::new();
    for key in &inputs.keys {
        let Some(kind) = KeyKind::from_label(&key.kind) else {
            return refuse(
                RefusalClass::UnknownKind,
                format!(
                    "key pose kind '{}' is not one this slice knows (first, extreme, last)",
                    key.kind
                ),
            );
        };
        if seen_kinds.contains(&kind) {
            return refuse(
                RefusalClass::Malformed,
                format!(
                    "shot '{}' declares the '{}' key pose twice",
                    inputs.id, key.kind
                ),
            );
        }
        seen_kinds.push(kind);
        check_label(&key.drawing_ref, "key drawing_ref")?;
    }
    if inputs.holds.is_empty() {
        return refuse(
            RefusalClass::Malformed,
            format!("shot '{}' needs at least one hold span", inputs.id),
        );
    }
    let mut next_from = 0u32;
    for span in &inputs.holds {
        if span.frames == 0 {
            return refuse(
                RefusalClass::Malformed,
                format!(
                    "hold span at frame {} of shot '{}' holds for 0 frames",
                    span.from_frame, inputs.id
                ),
            );
        }
        if span.from_frame != next_from {
            return refuse(
                RefusalClass::Malformed,
                format!(
                    "hold spans of shot '{}' must tile from frame 0 without gaps or overlaps: \
                     span at frame {} follows coverage to frame {next_from}",
                    inputs.id, span.from_frame
                ),
            );
        }
        next_from = next_from.saturating_add(span.frames);
    }
    if next_from != frames {
        return refuse(
            RefusalClass::Malformed,
            format!(
                "hold spans of shot '{}' cover {next_from} frames; the shot is {frames} frames \
                 ({} s at {SHOT_FPS} fps) — the hold sum must equal the frame count",
                inputs.id, inputs.seconds
            ),
        );
    }
    let record = shot_record(inputs);
    match project.shot(&inputs.id) {
        Some(existing) if *existing == record => Ok(Verdict::NoOp),
        Some(_) => refuse(
            RefusalClass::Conflict,
            format!(
                "shot '{}' already exists with a different definition",
                inputs.id
            ),
        ),
        None => {
            if project.shots.len() + 1 > limits::SHOTS_MAX {
                return refuse(
                    RefusalClass::Range,
                    format!(
                        "project already holds {} shots, the bound",
                        limits::SHOTS_MAX
                    ),
                );
            }
            Ok(Verdict::Apply)
        }
    }
}

// ---- apply -----------------------------------------------------------

/// Apply the decided `shot.define` op to the project.
pub fn apply_shot(project: &mut Project, op: &Op) {
    let Op::ShotDefine(inputs) = op else {
        unreachable!("apply_shot called with {}", op.verb())
    };
    let record = shot_record(inputs);
    let at = project.shots.partition_point(|shot| shot.id < record.id);
    if project.shots.get(at).map(|shot| &shot.id) == Some(&record.id) {
        project.shots[at] = record;
    } else {
        project.shots.insert(at, record);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        HIT_34_FRAMES, HIT_34_SEGMENTS, ShotDefineInput, decide_shot, frames_for_seconds,
        hit_34_holds, shot_record,
    };
    use crate::decide::Verdict;
    use crate::model::Project;
    use crate::op::Op;

    fn hit_input() -> ShotDefineInput {
        ShotDefineInput {
            id: "shot-hit".to_string(),
            seconds: f64::from(HIT_34_FRAMES) / f64::from(super::SHOT_FPS),
            size: "medium".to_string(),
            camera: "locked".to_string(),
            novelty: "the first hit".to_string(),
            route: "spec_timeline".to_string(),
            identity_ref: "hero".to_string(),
            keys: Vec::new(),
            holds: hit_34_holds()
                .iter()
                .map(|span| super::HoldSpanInput {
                    drawing: span.drawing,
                    from_frame: span.from_frame,
                    frames: span.frames,
                })
                .collect(),
        }
    }

    #[test]
    fn hit_34_segments_sum_to_the_preset_total() {
        let total: u32 = HIT_34_SEGMENTS.iter().map(|(_, frames)| frames).sum();
        assert_eq!(total, HIT_34_FRAMES);
        let spans = hit_34_holds();
        assert_eq!(spans.len(), HIT_34_SEGMENTS.len());
        assert_eq!(spans.iter().map(|span| span.frames).sum::<u32>(), 34);
        assert_eq!(spans.first().map(|span| span.from_frame), Some(0));
        assert_eq!(
            spans.last().map(|span| span.from_frame + span.frames),
            Some(34)
        );
    }

    #[test]
    fn whole_frame_lengths_resolve_and_fractional_ones_do_not() {
        assert_eq!(frames_for_seconds(1.5), Some(36));
        assert_eq!(frames_for_seconds(2.0), Some(48));
        assert_eq!(frames_for_seconds(0.1), None);
        assert_eq!(frames_for_seconds(0.0), None);
        assert_eq!(frames_for_seconds(-1.0), None);
        assert_eq!(frames_for_seconds(f64::NAN), None);
        assert_eq!(frames_for_seconds(601.0), None);
    }

    #[test]
    fn decide_admits_the_hit_and_refuses_by_name() {
        let project = Project::default();
        let op = Op::ShotDefine(hit_input());
        assert_eq!(decide_shot(&project, &op), Ok(Verdict::Apply));
        let record = shot_record(&hit_input());
        assert_eq!(record.frames, HIT_34_FRAMES);

        // Identical re-definition is a no-op; a differing one
        // conflicts.
        let mut project = Project::default();
        project.shots.push(record);
        assert_eq!(decide_shot(&project, &op), Ok(Verdict::NoOp));
        let mut changed = hit_input();
        changed.camera = "push-in".to_string();
        let err = decide_shot(&project, &Op::ShotDefine(changed)).expect_err("conflict");
        assert_eq!(err.code(), "TG-AUTH-CONFLICT");

        // An uncarried route refuses as NoRouteForShot.
        let mut unrouted = hit_input();
        unrouted.route = "diffusion_video".to_string();
        let err = decide_shot(&Project::default(), &Op::ShotDefine(unrouted)).expect_err("route");
        assert_eq!(err.code(), "TG-AUTH-UNKNOWN-KIND");
        assert!(
            err.message.contains("NoRouteForShot"),
            "refusal names the rule: {}",
            err.message
        );

        // A hold sum short of the frame count refuses.
        let mut short = hit_input();
        short.holds.pop();
        let err = decide_shot(&Project::default(), &Op::ShotDefine(short)).expect_err("sum");
        assert!(
            err.message.contains("hold sum must equal the frame count"),
            "refusal: {}",
            err.message
        );
    }
}
