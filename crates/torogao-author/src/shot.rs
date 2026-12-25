//! The shot family: `shot.define`, through the same
//! `decide()` → apply → op-log path as every other family,
//! and `shot.compile` — a non-mutating verb through the same
//! `decide()` gate — which binds a shot (or an ordered scene
//! of shots) to execution: it emits the deterministic
//! `shot-execution/1` document, the expanded frame schedule
//! (per shot: route, identity reference, frame count, and the
//! measured drawing count; per frame: global and shot-local
//! index, drawing, and hold-span index, annotated by route)
//! that the segment/motion execution steps consume. The
//! document is a schedule, not a render: it carries no
//! pixels, and the finish pipeline is a later stage.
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

/// The family's defining verb.
pub const SHOT_DEFINE_VERB: &str = "shot.define";

/// The family's execution-binding verb (non-mutating).
pub const SHOT_COMPILE_VERB: &str = "shot.compile";

/// The execution document's format name and version.
pub const SHOT_EXECUTION_FORMAT: &str = "shot-execution/1";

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
        SHOT_COMPILE_VERB => Some(ShotVerbSpec {
            name: SHOT_COMPILE_VERB,
            mutating: false,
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
        SHOT_COMPILE_VERB => {
            let inputs: ShotCompileInput =
                serde_json::from_value(inputs.clone()).or_else(|err| {
                    refuse(
                        RefusalClass::Malformed,
                        format!("inputs for '{verb}' do not match its schema: {err}"),
                    )
                })?;
            Ok(Op::ShotCompile(inputs))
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

/// Inputs of `shot.compile`: exactly one of `shot` (one shot
/// id) or `shots` (an ordered list of shot ids — a scene).
/// Naming both, or neither, refuses at the gate.
#[derive(Clone, Debug, Deserialize, PartialEq, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct ShotCompileInput {
    /// One shot id to compile.
    #[serde(default)]
    pub shot: Option<String>,
    /// An ordered scene of shot ids to compile.
    #[serde(default)]
    pub shots: Option<Vec<String>>,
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

// ---- compile ---------------------------------------------------------
//
// `shot.compile` binds planning records to execution. The gate
// (`decide_shot_compile`) resolves every named shot, re-checks
// the hold tiling arithmetically (a record edited behind the
// define gate cannot compile a broken schedule), and proves
// each route leg honourable from the shot's own data; the
// builder then expands the schedule. Route dispatch is by
// route label, and a label no route carries refuses as
// NoRouteForShot — by name, never a panic, never a silent
// substitution of another route.

/// One compiled execution document, with its scene totals.
#[derive(Clone, Debug, PartialEq)]
pub struct CompiledExecution {
    /// The canonical document text (`shot-execution/1`).
    pub text: String,
    /// Shots in the scene.
    pub shots: usize,
    /// Total frames across the scene.
    pub frames: u32,
}

/// The shot ids a compile names, in scene order.
fn scene_ids(inputs: &ShotCompileInput) -> Result<Vec<String>, Refusal> {
    match (&inputs.shot, &inputs.shots) {
        (Some(_), Some(_)) => refuse(
            RefusalClass::Malformed,
            "shot.compile names both 'shot' and 'shots'; name one shot or one ordered scene, not both"
                .to_string(),
        ),
        (Some(id), None) => Ok(vec![id.clone()]),
        (None, Some(ids)) => {
            if ids.is_empty() {
                return refuse(
                    RefusalClass::Malformed,
                    "shot.compile names an empty scene ('shots' is empty)".to_string(),
                );
            }
            if ids.len() > limits::SHOTS_MAX {
                return refuse(
                    RefusalClass::Range,
                    format!(
                        "shot.compile names {} shots, past the bound {}",
                        ids.len(),
                        limits::SHOTS_MAX
                    ),
                );
            }
            Ok(ids.clone())
        }
        (None, None) => refuse(
            RefusalClass::Malformed,
            "shot.compile names no shot: give 'shot' (one id) or 'shots' (an ordered scene)"
                .to_string(),
        ),
    }
}

/// Resolves the scene's shots against the project, in order.
fn resolve_scene<'p>(
    project: &'p Project,
    inputs: &ShotCompileInput,
) -> Result<Vec<&'p Shot>, Refusal> {
    let ids = scene_ids(inputs)?;
    let mut shots: Vec<&Shot> = Vec::with_capacity(ids.len());
    let mut total: u64 = 0;
    for id in &ids {
        check_id(id, "shot")?;
        if shots.iter().any(|shot| shot.id == *id) {
            return refuse(
                RefusalClass::Malformed,
                format!("shot.compile names shot '{id}' twice in one scene"),
            );
        }
        let Some(shot) = project.shot(id) else {
            return refuse(
                RefusalClass::UnknownTarget,
                format!(
                    "shot.compile names shot '{id}', which the project does not hold \
                     (NoShotForCompile)"
                ),
            );
        };
        total += u64::from(shot.frames);
        shots.push(shot);
    }
    if total > u64::from(limits::SHOT_SCENE_FRAMES_MAX) {
        return refuse(
            RefusalClass::Range,
            format!(
                "the scene totals {total} frames, past the compile bound {}",
                limits::SHOT_SCENE_FRAMES_MAX
            ),
        );
    }
    Ok(shots)
}

/// Re-checks a shot's hold tiling at compile time: the spans
/// tile the shot's frames from frame 0, exactly.
fn check_compile_holds(shot: &Shot) -> Result<(), Refusal> {
    if shot.holds.is_empty() {
        return refuse(
            RefusalClass::Malformed,
            format!(
                "shot '{}' cannot compile: it holds no spans (HoldTilingBroken)",
                shot.id
            ),
        );
    }
    let mut next_from = 0u32;
    for span in &shot.holds {
        if span.frames == 0 {
            return refuse(
                RefusalClass::Malformed,
                format!(
                    "shot '{}' cannot compile: hold span at frame {} holds for 0 frames \
                     (HoldTilingBroken)",
                    shot.id, span.from_frame
                ),
            );
        }
        if span.from_frame != next_from {
            return refuse(
                RefusalClass::Malformed,
                format!(
                    "shot '{}' cannot compile: hold spans do not tile from frame 0 — span at \
                     frame {} follows coverage to frame {next_from} (HoldTilingBroken)",
                    shot.id, span.from_frame
                ),
            );
        }
        next_from = next_from.saturating_add(span.frames);
    }
    if next_from != shot.frames {
        return refuse(
            RefusalClass::Malformed,
            format!(
                "shot '{}' cannot compile: hold spans cover {next_from} frames; the shot is \
                 {} frames (HoldTilingBroken)",
                shot.id, shot.frames
            ),
        );
    }
    Ok(())
}

/// The drawing number a key's drawing reference names: the
/// reference's trailing number (`sheet/hero-hit-2` names
/// drawing 2). A reference with no trailing number names no
/// drawing.
fn key_drawing(drawing_ref: &str) -> Option<u32> {
    let bytes = drawing_ref.as_bytes();
    let mut start = bytes.len();
    while start > 0 && bytes[start - 1].is_ascii_digit() {
        start -= 1;
    }
    if start == bytes.len() {
        return None;
    }
    drawing_ref[start..].parse().ok()
}

/// The key-frame annotations of a `spec_timeline` shot:
/// (shot-local frame, kind), in frame order, at most one per
/// frame (the earlier kind in canonical kind order wins a
/// shared frame). The first key sits at shot frame 0, the
/// last key at the final frame, and an extreme key at the
/// start of the hold span whose drawing its `drawing_ref`
/// names; an extreme key naming no span's drawing refuses as
/// NoSpanForKey.
fn key_frames(shot: &Shot) -> Result<Vec<(u32, KeyKind)>, Refusal> {
    let mut frames: Vec<(u32, KeyKind)> = Vec::new();
    let mut keys: Vec<&KeyPose> = shot.keys.iter().collect();
    keys.sort_by_key(|key| key.kind.rank());
    for key in keys {
        let frame = match key.kind {
            KeyKind::First => 0,
            KeyKind::Last => shot.frames - 1,
            KeyKind::Extreme => {
                let span = key_drawing(&key.drawing_ref)
                    .and_then(|drawing| shot.holds.iter().find(|span| span.drawing == drawing));
                let Some(span) = span else {
                    return refuse(
                        RefusalClass::UnknownTarget,
                        format!(
                            "shot '{}' extreme key names drawing_ref '{}', which matches no \
                             hold span's drawing (NoSpanForKey): the timeline compiler cannot \
                             place the key",
                            shot.id, key.drawing_ref
                        ),
                    );
                };
                span.from_frame
            }
        };
        if !frames.iter().any(|(at, _)| *at == frame) {
            frames.push((frame, key.kind));
        }
    }
    frames.sort_by_key(|(frame, kind)| (*frame, kind.rank()));
    Ok(frames)
}

/// Proves one shot's route leg honourable from its own data,
/// dispatching by route label.
fn check_route_leg(shot: &Shot) -> Result<(), Refusal> {
    match shot.route.label() {
        "layered_code" | "stage_3d" => Ok(()),
        "spec_timeline" => key_frames(shot).map(|_| ()),
        other => refuse(
            RefusalClass::UnknownKind,
            format!(
                "shot '{}' names route '{other}', which no estate route can carry \
                 (NoRouteForShot)",
                shot.id
            ),
        ),
    }
}

/// Decide the `shot.compile` op against the project. A compile
/// changes nothing, so admission is `Verdict::NoOp`; every
/// refusal the compile can raise is raised here, at the gate.
pub fn decide_shot_compile(project: &Project, op: &Op) -> Result<Verdict, Refusal> {
    let Op::ShotCompile(inputs) = op else {
        unreachable!("decide_shot_compile called with {}", op.verb())
    };
    for shot in resolve_scene(project, inputs)? {
        check_compile_holds(shot)?;
        check_route_leg(shot)?;
    }
    Ok(Verdict::NoOp)
}

fn field(name: &str, value: crate::ron::Ron) -> (String, crate::ron::Ron) {
    (name.to_string(), value)
}

/// Builds the `shot-execution/1` document for a decided
/// compile. Callers are decide()-admitted inputs (see
/// `decide_shot_compile`); the builder re-checks the tiling
/// and the route legs as it expands, so a document is never
/// emitted for a schedule the gate would refuse.
///
/// Determinism: shots expand in scene order, spans and frames
/// in index order, drawing counts from an ordered set — the
/// same project and shot list compile byte-identically.
pub fn compile_execution(project: &Project, op: &Op) -> Result<CompiledExecution, Refusal> {
    use crate::ron::Ron;
    let Op::ShotCompile(inputs) = op else {
        unreachable!("compile_execution called with {}", op.verb())
    };
    let shots = resolve_scene(project, inputs)?;
    let mut plans: Vec<Ron> = Vec::with_capacity(shots.len());
    let mut rows: Vec<Ron> = Vec::new();
    let mut global: u32 = 0;
    for shot in &shots {
        check_compile_holds(shot)?;
        let drawings: std::collections::BTreeSet<u32> =
            shot.holds.iter().map(|span| span.drawing).collect();
        plans.push(Ron::Struct(
            "ShotPlan".to_string(),
            vec![
                field("shot", Ron::Str(shot.id.clone())),
                field("route", Ron::Str(shot.route.label().to_string())),
                field("identity_ref", Ron::Str(shot.identity_ref.clone())),
                field("frames", Ron::Int(i64::from(shot.frames))),
                field(
                    "drawings",
                    Ron::Int(i64::try_from(drawings.len()).expect("drawing count fits i64")),
                ),
            ],
        ));
        let keys = if shot.route == MotionRoute::SpecTimeline {
            key_frames(shot)?
        } else {
            Vec::new()
        };
        for (span_index, span) in shot.holds.iter().enumerate() {
            for offset in 0..span.frames {
                let local = span.from_frame + offset;
                let mut fields = vec![
                    field("frame", Ron::Int(i64::from(global))),
                    field("shot", Ron::Str(shot.id.clone())),
                    field("shot_frame", Ron::Int(i64::from(local))),
                    field("drawing", Ron::Int(i64::from(span.drawing))),
                    field(
                        "span",
                        Ron::Int(i64::try_from(span_index).expect("span index fits i64")),
                    ),
                ];
                match shot.route.label() {
                    // A layered-code frame is the held drawing
                    // carried as a layer-stack frame — the
                    // marker the segment/motion consumers read.
                    "layered_code" => fields.push(field("layer_stack", Ron::Bool(true))),
                    "spec_timeline" => {
                        if let Some((_, kind)) = keys.iter().find(|(at, _)| *at == local) {
                            fields.push(field("key", Ron::Str(kind.label().to_string())));
                        }
                    }
                    // A stage-3D frame is a layout frame over
                    // the shot's drawing set.
                    "stage_3d" => fields.push(field("layout", Ron::Bool(true))),
                    other => {
                        return refuse(
                            RefusalClass::UnknownKind,
                            format!(
                                "shot '{}' names route '{other}', which no estate route can \
                                 carry (NoRouteForShot)",
                                shot.id
                            ),
                        );
                    }
                }
                rows.push(Ron::Struct("Frame".to_string(), fields));
                global += 1;
            }
        }
    }
    let document = Ron::Struct(
        "ShotExecution".to_string(),
        vec![
            field("format", Ron::Str(SHOT_EXECUTION_FORMAT.to_string())),
            field("shots", Ron::List(plans)),
            field("frames", Ron::List(rows)),
        ],
    );
    Ok(CompiledExecution {
        text: crate::ron::emit_document(&document),
        shots: shots.len(),
        frames: global,
    })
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

    fn compile_project() -> Project {
        // One shot per route, built through the records the
        // define gate admits.
        let mut layered = hit_input();
        layered.id = "shot-layered".to_string();
        layered.route = "layered_code".to_string();
        layered.keys = Vec::new();
        let mut timeline = hit_input();
        timeline.id = "shot-timeline".to_string();
        timeline.keys = vec![
            super::KeyPoseInput {
                kind: "first".to_string(),
                drawing_ref: "sheet/hero-hit-0".to_string(),
            },
            super::KeyPoseInput {
                kind: "extreme".to_string(),
                drawing_ref: "sheet/hero-hit-2".to_string(),
            },
            super::KeyPoseInput {
                kind: "last".to_string(),
                drawing_ref: "sheet/hero-hit-4".to_string(),
            },
        ];
        let mut staged = hit_input();
        staged.id = "shot-staged".to_string();
        staged.route = "stage_3d".to_string();
        staged.keys = Vec::new();
        let mut project = Project::default();
        for input in [layered, timeline, staged] {
            let record = shot_record(&input);
            project.shots.push(record);
        }
        project.shots.sort_by(|a, b| a.id.cmp(&b.id));
        project
    }

    #[test]
    fn compile_expands_all_three_routes_deterministically() {
        use super::{ShotCompileInput, compile_execution, decide_shot_compile};
        let project = compile_project();
        let op = Op::ShotCompile(ShotCompileInput {
            shot: None,
            shots: Some(vec![
                "shot-layered".to_string(),
                "shot-timeline".to_string(),
                "shot-staged".to_string(),
            ]),
        });
        assert_eq!(decide_shot_compile(&project, &op), Ok(Verdict::NoOp));
        let compiled = compile_execution(&project, &op).expect("compiles");
        assert_eq!(compiled.shots, 3);
        assert_eq!(compiled.frames, 3 * HIT_34_FRAMES);
        assert!(compiled.text.contains("format: \"shot-execution/1\""));
        // Each HIT_34 shot measures five distinct drawings.
        assert_eq!(compiled.text.matches("drawings: 5").count(), 3);
        // Route annotations: layer-stack frames, key frames,
        // layout frames.
        assert_eq!(compiled.text.matches("layer_stack: true").count(), 34);
        assert_eq!(compiled.text.matches("layout: true").count(), 34);
        assert!(compiled.text.contains("key: \"first\""));
        assert!(compiled.text.contains("key: \"extreme\""));
        assert!(compiled.text.contains("key: \"last\""));
        // Byte-identical across two compiles.
        let again = compile_execution(&project, &op).expect("compiles again");
        assert_eq!(compiled.text, again.text);
    }

    #[test]
    fn compile_refuses_unknown_shot_and_unplaceable_key_by_name() {
        use super::{ShotCompileInput, decide_shot_compile};
        let project = compile_project();
        let op = Op::ShotCompile(ShotCompileInput {
            shot: Some("shot-missing".to_string()),
            shots: None,
        });
        let err = decide_shot_compile(&project, &op).expect_err("unknown shot");
        assert_eq!(err.code(), "TG-AUTH-UNKNOWN-TARGET");
        assert!(err.message.contains("NoShotForCompile"), "{}", err.message);

        // An extreme key whose drawing_ref names no span's
        // drawing refuses as NoSpanForKey.
        let mut project = compile_project();
        let timeline = project
            .shots
            .iter_mut()
            .find(|shot| shot.id == "shot-timeline")
            .expect("timeline shot");
        timeline.keys[1].drawing_ref = "sheet/hero-hit-x".to_string();
        let op = Op::ShotCompile(ShotCompileInput {
            shot: Some("shot-timeline".to_string()),
            shots: None,
        });
        let err = decide_shot_compile(&project, &op).expect_err("unplaceable key");
        assert!(err.message.contains("NoSpanForKey"), "{}", err.message);
    }
}
