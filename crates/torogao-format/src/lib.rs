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
//! drift-gated by digest ([`replicas`]).
//!
//! Port phase: RP1 brings the container reader and writer,
//! the payload record layer, the JSON byte form, and the
//! model validator; RP2 completes the record set the engine
//! consumes.

#![forbid(unsafe_code)]

pub mod container;
pub mod error;
pub mod facecurves;
pub mod fluid_shot;
pub mod jsonfmt;
pub mod limits;
pub mod mmd_ingest;
pub mod model;
pub mod motion_clip;
pub mod motion_clip_eval;
pub mod motion_clip_events;
pub mod motion_clip_exposure;
pub mod paired_scene;
pub mod parse_error;
pub mod payload;
pub mod raw;
pub mod replicas;
pub mod validate;
pub mod value;

pub use container::{
    ContainerScan, ExtSection, InpFile, TextureSlot, build_inp, read_inp, scan_container,
    write_with_ext,
};
pub use error::{FormatResult, TorogaoError};
pub use facecurves::{FACECURVES_FORMAT, FaceError, FaceReport, FaceResult, validate_facecurves};
pub use model::{FormatWarning, LEGACY_MODEL_FORMAT_TOKEN, MODEL_FORMAT_TOKEN, Model, ParsedModel};
pub use motion_clip::{
    ClipError, ClipReport, ClipResult, MOTION_CLIP_FORMAT, canonical_bytes, freeze_document,
    freeze_hash, shader_spirv_sha256, validate_clip, validate_document,
};
pub use motion_clip_eval::{
    Channel as Clip2Channel, Clip2, ClipEvalError, ClipEvalResult, FrameRange as Clip2FrameRange,
    HitstopSchedule, HitstopWindow, Key as Clip2Key, Rate as Clip2Rate, Target as Clip2Target,
    TargetKind as Clip2TargetKind, parse_clip2,
};
pub use motion_clip_events::{
    ClipEvent, EVENT_NAMES, census as event_census, events_at, events_from_document,
    events_from_section, events_to_value,
};
pub use paired_scene::{
    CONTACT_STIFFNESS, PAIRED_SCENE_FORMAT, SceneError, SceneReport, SceneResult,
    freeze_scene_document, validate_scene, validate_scene_document,
};
pub use parse_error::ParseError;
pub use payload::{NodeKind, NodeRecord, PayloadDoc, decode_node_record, decode_payload};
pub use replicas::{
    REPLICAS_FORMAT, RegistrySummary, ReplicaChannel, ReplicaEntry, ReplicaError, ReplicaGlb,
    ReplicaRegistry, ReplicaResult, entries_digest, parse_registry, validate_registry,
};
pub use validate::parse_model;

#[cfg(test)]
mod tests {
    /// The skeleton's one verifiable fact: the workspace member
    /// builds under its contracted name.
    #[test]
    fn workspace_member_builds_under_its_contracted_name() {
        assert_eq!(env!("CARGO_PKG_NAME"), "torogao-format");
    }
}
