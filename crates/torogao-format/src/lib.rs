//! Torogao's format layer.
//!
//! This crate owns the INP1 container and the vendor-extension
//! records: parsing untrusted files with bounded work, and
//! byte-stable serialization (the same record always
//! serializes to the same bytes, so exports can be compared
//! byte for byte). It also owns the rig-model format — the
//! `.model.json` document the rig exporter writes and the
//! `rig-check` validator reads — including the one match site
//! where the model's format token is classified under ruling
//! RP1-D1 (see [`validate::classify_format_token`]). And it owns
//! the `fluid-shot` format — fluid-sim shot documents, their cache
//! manifests, and the fail-closed loader ([`fluid_shot`]). And it
//! owns the `ache-replicas/1` registry — the ache toy-replica
//! index, generated from its source tree of record and
//! drift-gated by digest ([`replicas`]). And it owns the
//! facestate formats — `facestate-recipes/1` expression
//! recipe tables over a `fac-panel-census/1` panel census,
//! and `facestate-lipsync/1` baked per-line lip-sync assets
//! with their deterministic player ([`facestate`]), held as
//! shared-core so torogao and lumen bundle the one
//! implementation independently. And it owns the
//! `part-spec-skinning/1` declaration — the optional skinning
//! block of `part-spec/1` (bone chains, per-vertex weights or
//! a named reference, texture-page assignment, and the M-6
//! weight-distribution class under the S-A5 stratum rule;
//! [`part_spec_skinning`]), likewise shared-core. And it owns
//! the deterministic IK stage — closed-form two-bone and
//! look-at solvers over FK joint positions, with the
//! rigging skill's pole discipline carried into the runtime
//! contract ([`ik`]), likewise shared-core.
//!
//! Port phase: RP1 brings the container reader and writer,
//! the payload record layer, the JSON byte form, and the
//! model validator; RP2 completes the record set the engine
//! consumes.

#![forbid(unsafe_code)]

pub mod blink_gate;
pub mod cel_timeline;
pub mod clip_companions;
pub mod clip_engine;
pub mod clip_export;
pub mod clip_registry;
pub mod composite;
pub mod container;
pub mod cubism_keyforms;
pub mod error;
pub mod facecurves;
pub mod facestate;
pub mod fluid_shot;
pub mod ik;
pub mod jsonfmt;
pub mod limits;
pub mod mmd_ingest;
pub mod model;
pub mod motion_clip;
pub mod motion_clip_eval;
pub mod motion_clip_events;
pub mod motion_clip_exposure;
pub mod motion_clip_inplace;
pub mod motion_clip_surface;
pub mod motion_contact;
pub mod multiplane;
pub mod paired_scene;
pub mod parse_error;
pub mod part_spec_skinning;
pub mod payload;
pub mod pin_gate;
pub mod pose_library;
pub mod raw;
pub mod replicas;
pub mod symmetry;
pub mod timeline;
pub mod validate;
pub mod value;
pub mod vat;

pub use blink_gate::{
    BlinkGateError, BlinkGateResult, BlinkMeasurement, BlinkPulse, BlinkReport, SubGateOutcome,
    SubGateStatus, measure_blink, verify_blink_conformance,
};
pub use cel_timeline::{
    CameraKey, CameraState, CameraTrack, CelReport, CelTimeline, CelTrack, Easing, HoldKey,
    HoldTrack, SoundClip, SoundTrack,
};
pub use clip_companions::{
    CompanionError, CompanionResult, LIPSYNC_BINDING_FORMAT, LipsyncReport, ManifestReport,
    PIN_DECLARATION_FORMAT, PinReport, SECONDARY_MOTION_FORMAT, SEGMENT_MANIFEST_FORMAT,
    SecondaryReport, check_manifest_against_clip, resolve_lipsync_lines, validate_lipsync_binding,
    validate_pin_declaration, validate_secondary_sidecar, validate_segment_manifest,
};
pub use clip_engine::FormatClipEngine;
pub use clip_registry::{
    ADMITTED_CLIPS_FORMAT, ClipRegistry, RegistryEntry, RegistryExclusion, admit_for_playback,
    embedded_registry, moondeep_registry, parse_registry as parse_admitted_registry,
    registry_entries_digest, sau_mixamo_registry,
};
pub use composite::{
    BlendMode as CgBlendMode, COMPOSITE_FORMAT, CgError, CgResult, CompositeReport, Edge as CgEdge,
    Frame as CgFrame, Graph as CgGraph, Node as CgNode, Op as CgOp,
    canonical_bytes as composite_canonical_bytes, evaluate as evaluate_composite, freeze_graph,
    freeze_hash as composite_freeze_hash, graph_sheet, parse_graph,
    validate_document as validate_composite_document, validate_graph,
};
pub use container::{
    ContainerScan, ExtSection, InpFile, TextureSlot, build_inp, read_inp, scan_container,
    write_with_ext,
};
pub use cubism_keyforms::{
    KEYFORM_GRID_FORMAT, KeyformError, KeyformGridReport, KeyformResult, TARGET_KINDS,
    validate_keyform_grid, validate_keyform_grid_document,
};
pub use error::{FormatResult, TorogaoError};
pub use facecurves::{FACECURVES_FORMAT, FaceError, FaceReport, FaceResult, validate_facecurves};
pub use facestate::{
    BakedLine, BlinkDeclaration, BlinkRule, FacestateError, FacestateResult, LIPSYNC_FORMAT,
    LineSequence, LipsyncAsset, LipsyncKey, LipsyncManifest, PANEL_CENSUS_FORMAT, PanelCensus,
    PanelChannel, RECIPES_FORMAT, Recipe, RecipeProtocol, RecipeTable, ScalarChannel, VisemeAnchor,
    apply_recipe, bake_line, blink_suppressed, canonical_json, census_from_glb, parse_baked_line,
    parse_line_sequence, parse_panel_census, parse_recipe_table, player_load, player_sample, q6,
    require_valid, value_sha256, verify_table,
};
pub use ik::{
    BEND_PLANE_EPSILON, IkError, IkPoint, IkPose, IkResult, IkStage, IkStatus, LookAtBasis,
    LookAtChain, LookAtSolution, TwoBoneChain, TwoBoneSolution, solve_look_at, solve_two_bone,
};
pub use model::{FormatWarning, LEGACY_MODEL_FORMAT_TOKEN, MODEL_FORMAT_TOKEN, Model, ParsedModel};
pub use motion_clip::{
    ClipError, ClipReport, ClipResult, MOTION_CLIP_FORMAT, canonical_bytes, freeze_document,
    freeze_hash, shader_spirv_sha256, validate_clip, validate_document,
};
pub use motion_clip_eval::{
    Channel as Clip2Channel, Clip2, ClipEvalError, ClipEvalResult, FrameRange as Clip2FrameRange,
    HitstopSchedule, HitstopWindow, Key as Clip2Key, Rate as Clip2Rate, Target as Clip2Target,
    TargetKind as Clip2TargetKind, parse_clip2, parse_clip2_admitted,
};
pub use motion_clip_events::{
    ClipEvent, EVENT_NAME_BYTES_MAX, EVENT_NAMES, census as event_census, events_at,
    events_from_document, events_from_section, events_to_value, free_event_names,
    is_well_known_event_name,
};
pub use motion_clip_inplace::{
    InPlaceOptions, InPlaceReport, InPlaceSpace, InPlaceVariant, in_place_document,
};
pub use motion_clip_surface::{
    SurfaceFrame, SurfaceLayer, SurfacePoint, surface_from_document, surface_from_section,
    surface_to_value,
};
pub use motion_contact::{
    ANCHORS_FORMAT as CONTACT_ANCHORS_FORMAT, Anchor as ContactAnchor,
    AnchorKind as ContactAnchorKind, AnchorSet as ContactAnchorSet,
    CHECK_FORMAT as CONTACT_CHECK_FORMAT, CONTACT_FORMAT, CheckRun as ContactCheckRun,
    ClipSampler as ContactClipSampler, ContactError, ContactPair, ContactResult, ContactSet,
    Coupling as ContactCoupling, FrameMeasure as ContactFrameMeasure, FrameRow as ContactFrameRow,
    HeadFrame as ContactHeadFrame, InputIds as ContactInputIds, InsideVert as ContactInsideVert,
    OFFSETS_FORMAT as CONTACT_OFFSETS_FORMAT, PairBand as ContactPairBand,
    PairState as ContactPairState, PoseState as ContactPoseState, Rig as ContactRig,
    Role as ContactRole, RoundInfo as ContactRoundInfo, Scene as ContactScene,
    SolveOutput as ContactSolveOutput, TRACE_FORMAT as CONTACT_TRACE_FORMAT, base_poses,
    canonical_json as contact_canonical_json, determine_head_frame, document_sha256,
    frame_measure as contact_frame_measure, is_authored as contact_is_authored, pose_from_offsets,
    r3 as contact_r3, r4 as contact_r4, run_check as run_contact_check,
    sha256_of as contact_sha256_of, signed_surface_gap, solve as solve_contact,
};
pub use motion_scene_core::{motion_scene, motion_state};
pub use motion_state::{
    ChannelKey as StateChannelKey, ClipRef as StateClipRef, CmpOp as StateCmpOp,
    Condition as StateCondition, FrameSample as StateFrameSample, Layer as StateLayer,
    LayerFrame as StateLayerFrame, LayerWeight as StateLayerWeight, MOTION_STATE_FORMAT,
    MotionSet as StateMotionSet, ParamKind as StateParamKind, Parameter as StateParameter,
    Script as StateScript, ScriptAction as StateScriptAction, State, StateError, StatePlayer,
    StateReport, StateResult, StateSet, StateSource, Transition as StateTransition,
    channel_text as state_channel_text, freeze_state_document, parse_script as parse_state_script,
    parse_state_set, run_script as run_state_script, trace_digest as state_trace_digest,
    trace_lines as state_trace_lines, validate_state_document, validate_state_set,
};
pub use multiplane::{
    Anchor as MpAnchor, Camera as MpCamera, CameraKey as MpCameraKey, Layer as MpLayer,
    LayerKey as MpLayerKey, MULTIPLANE_FORMAT, MpError, MpResult, Multiplane, MultiplaneReport,
    Pegbar as MpPegbar, Placement as MpPlacement, ResolvedFrame as MpResolvedFrame,
    freeze_scene as freeze_multiplane_scene, parse_scene as parse_multiplane_scene,
    resolve as resolve_multiplane, staging_sheet as multiplane_staging_sheet,
    validate_scene as validate_multiplane_scene,
};
pub use paired_scene::{
    CONTACT_STIFFNESS, PAIRED_SCENE_FORMAT, SceneError, SceneReport, SceneResult,
    freeze_scene_document, validate_scene, validate_scene_document,
};
pub use parse_error::ParseError;
pub use part_spec_skinning::{
    INFLUENCE_CEILING_3D, SKINNING_EXTENSION, SkinningError, SkinningPartSummary, SkinningResult,
    SkinningSummary, Stratum, WeightClass, WeightsMode, compute_weight_class, entropy_band_name,
    skinning_block, validate_skinning,
};
pub use payload::{NodeKind, NodeRecord, PayloadDoc, decode_node_record, decode_payload};
pub use pose_library::{
    PoseReport, apply_pose, blend_pose, flip_pose, validate_pose_record, validate_pose_record_bytes,
};
pub use replicas::{
    REPLICAS_FORMAT, RegistrySummary, ReplicaChannel, ReplicaEntry, ReplicaError, ReplicaGlb,
    ReplicaRegistry, ReplicaResult, entries_digest, parse_registry, validate_registry,
};
pub use symmetry::{
    Mirror, SYMMETRY_TABLE_FORMAT, SymmetryTable, embedded_fleet_panel_table, parse_symmetry_table,
    symmetry_payload_digest,
};
pub use timeline::{
    TIMELINE_FORMAT, TimelineError, TimelineResult, compile_timeline, decompose_clip,
    diff_timelines,
};
pub use validate::parse_model;
pub use vat::{
    Bake as VatBake, VAT_CLIP_FORMAT, VAT_FORMAT, VatError, VatResult, bake_clip as vat_bake_clip,
    sha256_hex as vat_sha256_hex,
};

#[cfg(test)]
mod tests {
    /// The skeleton's one verifiable fact: the workspace member
    /// builds under its contracted name.
    #[test]
    fn workspace_member_builds_under_its_contracted_name() {
        assert_eq!(env!("CARGO_PKG_NAME"), "torogao-format");
    }
}
