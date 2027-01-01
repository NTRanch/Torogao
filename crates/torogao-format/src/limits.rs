//! Format bounds, mirroring SPEC.md section 11 one-for-one. Every
//! limit a validator enforces lives here with its unit in the name
//! or the doc comment; no magic numbers elsewhere in the crate.

/// Maximum asset file size, in bytes (16 MiB).
pub const INPUT_BYTES_MAX: usize = 16_777_216;
/// Maximum id length, in bytes.
pub const ID_BYTES_MAX: usize = 64;
/// Maximum free-text field length, in bytes (generator, names).
pub const NAME_BYTES_MAX: usize = 128;
/// Maximum texture source path length, in bytes.
pub const PATH_BYTES_MAX: usize = 256;

pub const PARAMETERS_MAX: usize = 512;
pub const COMBINED_TERMS_MAX: usize = 16;
pub const PARTS_MAX: usize = 256;
pub const TEXTURES_MAX: usize = 64;
pub const DEFORMERS_MAX: usize = 512;
pub const MESHES_MAX: usize = 1024;
pub const PHYSICS_GROUPS_MAX: usize = 64;
pub const STRANDS_PER_GROUP_MAX: usize = 32;
pub const PARTICLES_PER_STRAND_MAX: usize = 64;

pub const VERTICES_PER_MESH_MAX: usize = 65_536;
pub const INDICES_PER_MESH_MAX: usize = 393_216;
pub const KEYS_PER_AXIS_MAX: usize = 32;
pub const KEYFORMS_PER_OBJECT_MAX: usize = 1024;
pub const TREE_DEPTH_MAX: usize = 64;

/// Maximum absolute value of any model-space coordinate component.
pub const COORD_MAGNITUDE_MAX: f32 = 1e6;
/// Maximum absolute component of gravity / wind accelerations,
/// in model units per second squared.
pub const ACCEL_MAGNITUDE_MAX: f32 = 1e5;
/// Draw order range (inclusive both ends).
pub const DRAW_ORDER_MIN: i32 = -10_000;
pub const DRAW_ORDER_MAX: i32 = 10_000;

// Motion-clip bounds (torogao-motion-clip/2, FORMATS.md).
/// Maximum clip name / field length, in bytes.
pub const CLIP_NAME_BYTES_MAX: usize = 128;
/// Maximum channels in one clip.
pub const CLIP_CHANNELS_MAX: usize = 1024;
/// Maximum keys in one channel.
pub const CLIP_KEYS_PER_CHANNEL_MAX: usize = 65_536;
/// Maximum shader modules in one clip.
pub const CLIP_SHADER_MODULES_MAX: usize = 32;
/// Maximum shader module source length, in bytes.
pub const CLIP_SHADER_SOURCE_BYTES_MAX: usize = 262_144;
/// Maximum declared uniforms in one shader module.
pub const CLIP_UNIFORMS_PER_MODULE_MAX: usize = 64;

/// Maximum op log entries in one clip.
pub const CLIP_OP_LOG_MAX: usize = 100_000;
/// Maximum segment-annotation entries in one clip (the
/// optional `segments` field, FORMATS.md amendment
/// 2026-12-07).
pub const CLIP_SEGMENTS_MAX: usize = 65_536;
/// Maximum segment-annotation description length, in bytes.
/// Equal to `timeline::TIMELINE_DESC_BYTES_MAX` by
/// specification (the same amendment): a description the
/// timeline layer accepts, the clip census accepts.
pub const CLIP_SEGMENT_DESC_BYTES_MAX: usize = 1024;

/// Maximum surface points in one clip's surface layer
/// (the `surface` section of torogao-motion-clip/2).
pub const CLIP_SURFACE_POINTS_MAX: usize = 65_536;
/// Maximum absolute component of a surface-layer vector
/// (rest position, rest direction, residual), in metres.
pub const CLIP_SURFACE_COMPONENT_MAGNITUDE_MAX: f64 = 1e6;

// Cel-timeline bounds (torogao-cel-timeline/1, FORMATS.md).
/// Maximum tracks in one cel-timeline document.
pub const CEL_TRACKS_MAX: usize = 64;
/// Maximum keys in one cel-timeline track.
pub const CEL_KEYS_PER_TRACK_MAX: usize = 65_536;
/// Maximum sound clips in one cel-timeline track.
pub const CEL_CLIPS_PER_TRACK_MAX: usize = 4_096;
/// Maximum frames a cel-timeline range may span.
pub const CEL_RANGE_FRAMES_MAX: i64 = 100_000;
/// Maximum declared frames per second.
pub const CEL_FPS_MAX: i64 = 1_000;
/// Maximum sound clip duration, in seconds (one day).
pub const CEL_CLIP_SECONDS_MAX: f64 = 86_400.0;

// Paired-scene bounds (torogao-paired-scene/1, FORMATS.md).
/// Maximum rig instances in one paired scene.
pub const SCENE_INSTANCES_MAX: usize = 4;
/// Maximum declared contacts on one contact sheet.
pub const SCENE_CONTACTS_MAX: usize = 64;
/// Maximum joint-name length on a contact endpoint, in bytes.
pub const SCENE_JOINT_BYTES_MAX: usize = 128;
/// Maximum waiver reason length, in bytes.
pub const SCENE_WAIVER_BYTES_MAX: usize = 256;
/// Maximum prop instances in one paired scene.
pub const SCENE_PROPS_MAX: usize = 32;
/// Maximum channels on one prop instance.
pub const SCENE_PROP_CHANNELS_MAX: usize = 64;
/// Maximum keys in one prop channel.
pub const SCENE_PROP_KEYS_PER_CHANNEL_MAX: usize = 4096;
/// Maximum prop channel name length, in bytes.
pub const SCENE_PROP_CHANNEL_NAME_BYTES_MAX: usize = 128;
/// Maximum prop channel unit length, in bytes.
pub const SCENE_PROP_CHANNEL_UNIT_BYTES_MAX: usize = 32;
/// Maximum declared pins in one paired scene (Lane F1).
pub const SCENE_PINS_MAX: usize = 64;
/// Maximum bones in one pin's reaching chain (Lane F1).
pub const SCENE_PIN_CHAIN_MAX: usize = 16;

// Motion-clip evaluator bounds (torogao-motion-clip/2): the
// evaluator of record's own parse bounds, carried from the
// trial viewer's clip2 reader. They differ from the
// validator's bounds above on purpose — the evaluator reads
// documents the strict validator may refuse, and narrowing
// these would change which documents evaluate.
/// Maximum evaluated clip document size, in bytes (64 MiB).
pub const CLIP_EVAL_BYTES_MAX: usize = 67_108_864;
/// Maximum channels in one evaluated clip.
pub const CLIP_EVAL_CHANNELS_MAX: usize = 4096;
/// Maximum keys across all channels in one evaluated clip.
pub const CLIP_EVAL_KEYS_TOTAL_MAX: usize = 1_000_000;
/// Maximum value components in one evaluated key.
pub const CLIP_EVAL_COMPONENTS_MAX: usize = 4;

// Admitted-clips registry bounds (torogao-admitted-clips/1).
/// Maximum admitted entries in one registry.
pub const REGISTRY_ENTRIES_MAX: usize = 4096;
/// Maximum named exclusions in one registry.
pub const REGISTRY_EXCLUSIONS_MAX: usize = 256;

// Symmetry table bounds (torogao-symmetry-table/1).
/// Maximum joint pairs in one symmetry table.
pub const SYMMETRY_PAIRS_MAX: usize = 512;
/// Maximum centre joints in one symmetry table.
pub const SYMMETRY_CENTRE_MAX: usize = 512;
/// Maximum bytes in one symmetry-table name.
pub const SYMMETRY_NAME_BYTES_MAX: usize = 128;

// Facecurves bounds (torogao-facecurves/1, FORMATS.md).
/// Maximum facecurves document size, in bytes (64 MiB).
pub const FACE_BYTES_MAX: usize = 67_108_864;
/// Maximum channels in one facecurves document.
pub const FACE_CHANNELS_MAX: usize = 1024;
/// Maximum frames in one facecurves document.
pub const FACE_FRAMES_MAX: u64 = 1_000_000;
/// Maximum channel name length, in bytes.
pub const FACE_NAME_BYTES_MAX: usize = 128;

// Facestate bounds (facestate-recipes/1, facestate-lipsync/1).
/// Maximum facestate document size, in bytes (16 MiB).
pub const FACESTATE_BYTES_MAX: usize = 16_777_216;
/// Maximum channels on one Fac_ panel census.
pub const FACESTATE_PANEL_CHANNELS_MAX: usize = 512;
/// Maximum recipes in one recipe table.
pub const FACESTATE_RECIPES_MAX: usize = 256;
/// Maximum viseme anchors on one line sequence.
pub const FACESTATE_ANCHORS_PER_LINE_MAX: usize = 4096;
/// Maximum baked keys on one lip-sync line (ten minutes at
/// 60 Hz).
pub const FACESTATE_KEYS_PER_LINE_MAX: usize = 36_000;
/// Maximum channels on one baked lip-sync line.
pub const FACESTATE_LINE_CHANNELS_MAX: usize = 512;

// Companion-document bounds (T2/GAP-03..06, FORMATS.md).
/// Maximum name / field length in a companion document, in bytes.
pub const COMPANION_NAME_BYTES_MAX: usize = 128;
/// Maximum segments in one segment manifest.
pub const COMPANION_SEGMENTS_MAX: usize = 256;
/// Maximum anchors in one pin declaration record.
pub const COMPANION_ANCHORS_MAX: usize = 256;
/// Maximum secondary-motion components in one sidecar.
pub const COMPANION_COMPONENTS_MAX: usize = 1024;
/// Maximum colliders in one secondary-motion sidecar.
pub const COMPANION_COLLIDERS_MAX: usize = 4096;
/// Maximum bones in one component's bone chain.
pub const COMPANION_BONES_PER_CHAIN_MAX: usize = 1024;
/// Maximum bound lines in one lip-sync binding.
pub const COMPANION_LINES_MAX: usize = 4096;

// Keyform-grid companion bounds (T8/GAP-12, FORMATS.md).
/// Maximum parameters in one keyform-grid document.
pub const KEYFORM_PARAMETERS_MAX: usize = 512;
/// Maximum grids in one keyform-grid document.
pub const KEYFORM_GRIDS_MAX: usize = 1024;
/// Maximum targets in one keyform-grid document.
pub const KEYFORM_TARGETS_MAX: usize = 8192;
/// Maximum keys on one grid axis.
pub const KEYFORM_KEYS_PER_AXIS_MAX: usize = 64;
/// Maximum binding index a grid or target may name.
pub const KEYFORM_BINDING_INDEX_MAX: u64 = 1024;
