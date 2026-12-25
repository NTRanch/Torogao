//! Authoring bounds. Every limit the crate enforces lives here
//! with its unit in the name or the doc comment. Model-shaped
//! limits reuse `torogao_format::limits` so an authored project
//! never admits a value the model format would refuse.

pub use torogao_format::limits::{
    COORD_MAGNITUDE_MAX, DEFORMERS_MAX, ID_BYTES_MAX, INDICES_PER_MESH_MAX,
    KEYFORMS_PER_OBJECT_MAX, KEYS_PER_AXIS_MAX, NAME_BYTES_MAX, PARAMETERS_MAX, TREE_DEPTH_MAX,
    VERTICES_PER_MESH_MAX,
};

/// Maximum assets per project (one per separated layer at most).
pub const ASSETS_MAX: usize = 1024;
/// Maximum audio-binding rows per project.
pub const AUDIO_BINDINGS_MAX: usize = 256;
/// Maximum layers in one hypnosis track's stack.
pub const HYPNOSIS_LAYERS_MAX: usize = 16;
/// Maximum gain offset magnitude for a hypnosis layer, in dB.
pub const HYPNOSIS_GAIN_OFFSET_DB_MAX: f64 = 48.0;
/// Maximum visual-binding rows per project.
pub const VISUAL_BINDINGS_MAX: usize = 256;
/// Maximum declared duration of a visual loop, in seconds.
pub const VISUAL_LOOP_SECONDS_MAX: f64 = 3600.0;
/// Maximum draw-order band number (inclusive); bands are 0..=99.
pub const DRAW_BAND_MAX: u32 = 99;
/// Maximum index within a draw-order band (inclusive).
pub const DRAW_INDEX_MAX: u32 = 99;
/// Maximum expressions per project.
pub const EXPRESSIONS_MAX: usize = 256;
/// Maximum rows (parameter or visibility) in one expression.
pub const EXPRESSION_ROWS_MAX: usize = 512;
/// Maximum glue records per project.
pub const GLUES_MAX: usize = 1024;
/// Maximum vertex pairs in one glue record.
pub const GLUE_PAIRS_MAX: usize = 4096;
/// Maximum PNG source size accepted by intake, in bytes (128 MiB).
pub const IMAGE_SOURCE_BYTES_MAX: u64 = 134_217_728;
/// Maximum image side accepted by intake, in pixels (the 8K target).
pub const IMAGE_SIDE_MAX: u32 = 8192;
/// Maximum size of one op-input JSON document, in bytes (64 MiB).
pub const INPUT_BYTES_MAX: u64 = 67_108_864;
/// Maximum rig-model file size accepted by import, in bytes. The
/// format's own input bound.
pub const MODEL_SOURCE_BYTES_MAX: u64 = torogao_format::limits::INPUT_BYTES_MAX as u64;
/// Maximum op-log size read by replay, in bytes (256 MiB).
pub const OPS_LOG_BYTES_MAX: u64 = 268_435_456;
/// Maximum op-log records read by replay.
pub const OPS_LOG_RECORDS_MAX: usize = 1_000_000;
/// Maximum parts per project (the model's mesh bound: every
/// drawable part exports as one mesh).
pub const PARTS_MAX: usize = torogao_format::limits::MESHES_MAX;
/// Maximum free-text bytes in a provenance or stamp field.
pub const PROVENANCE_TEXT_BYTES_MAX: usize = 512;
/// Maximum project file size, in bytes (64 MiB).
pub const PROJECT_BYTES_MAX: u64 = 67_108_864;
/// Maximum PSD source size accepted by intake, in bytes (512 MiB).
pub const PSD_SOURCE_BYTES_MAX: u64 = 536_870_912;
/// Maximum layer records in one PSD.
pub const PSD_LAYERS_MAX: usize = 1024;
/// Maximum nesting depth of a RON document.
pub const RON_DEPTH_MAX: usize = 32;
/// Maximum ops in one script run.
pub const SCRIPT_OPS_MAX: usize = 10_000;
/// Maximum variant sets per project.
pub const VARIANT_SETS_MAX: usize = 256;

// ---- AUTH-G (game layer) bounds ----------------------------------

/// Maximum characters in one game.
pub const GAME_CHARACTERS_MAX: usize = 256;
/// Maximum choices in one game.
pub const GAME_CHOICES_MAX: usize = 1024;
/// Maximum options in one choice.
pub const GAME_CHOICE_OPTIONS_MAX: usize = 64;
/// Bound on a gallery category's text length, in bytes.
pub const GAME_CATEGORY_TEXT_BYTES_MAX: usize = 128;
/// Maximum endings in one game.
pub const GAME_ENDINGS_MAX: usize = 256;
/// Maximum gallery entries in one game.
pub const GAME_GALLERY_ENTRIES_MAX: usize = 1024;
/// Maximum migration steps in one save schema.
pub const GAME_MIGRATIONS_MAX: usize = 1024;
/// Maximum save slots a schema may declare (Amendment 2 §G3.3).
pub const GAME_SAVE_SLOTS_MAX: u32 = 64;
/// Maximum schedules in one game (one per character at most).
pub const GAME_SCHEDULES_MAX: usize = 256;
/// Maximum condition overrides in one schedule.
pub const GAME_SCHEDULE_OVERRIDES_MAX: usize = 64;
/// Maximum scene rig bindings in one game.
pub const GAME_SCENE_BINDINGS_MAX: usize = 4096;
/// Maximum scene exits in one game.
pub const GAME_SCENE_EXITS_MAX: usize = 4096;
/// Maximum appearance slots on one character's doll.
pub const GAME_APPEARANCE_SLOTS_MAX: usize = 64;
/// Maximum conditions in one game.
pub const GAME_CONDITIONS_MAX: usize = 1024;
/// Maximum size of `content.ron`, in bytes (64 MiB).
pub const GAME_CONTENT_BYTES_MAX: u64 = 67_108_864;
/// Maximum prose entries in `content.ron`.
pub const GAME_CONTENT_ENTRIES_MAX: usize = 16_384;
/// Maximum bytes of prose in one `content.ron` entry.
pub const GAME_CONTENT_TEXT_BYTES_MAX: usize = 16_384;
/// Maximum dialogue lines in one game.
pub const GAME_DIALOGUE_LINES_MAX: usize = 16_384;
/// Maximum effect sets in one game.
pub const GAME_EFFECT_SETS_MAX: usize = 1024;
/// Maximum atoms in one effect set.
pub const GAME_EFFECT_ATOMS_MAX: usize = 256;
/// Maximum expression depth (nodes on the longest root-to-leaf
/// path). The project document's own depth bound leaves room for
/// the records wrapping an expression.
pub const GAME_EXPR_DEPTH_MAX: usize = 24;
/// Maximum expression nodes in one expression tree.
pub const GAME_EXPR_NODES_MAX: usize = 4096;
/// Maximum fail-ceiling channels in one game (P2-9).
pub const GAME_FAIL_CEILINGS_MAX: usize = 256;
/// Maximum gain rows in one fail-ceiling channel (P2-9).
pub const GAME_FAIL_CEILING_GAINS_MAX: usize = 64;
/// Maximum flags in one game.
pub const GAME_FLAGS_MAX: usize = 1024;
/// Maximum interaction grids in one game (P2-8).
pub const GAME_INTERACTIONS_MAX: usize = 256;
/// Maximum camera presets in one interaction grid (P2-8).
pub const GAME_INTERACTION_CAMERAS_MAX: usize = 64;
/// Maximum cells in one interaction grid (P2-8).
pub const GAME_INTERACTION_CELLS_MAX: usize = 1024;
/// Maximum body nodes in one interaction grid (P2-8).
pub const GAME_INTERACTION_NODES_MAX: usize = 128;
/// Maximum tools in one interaction grid (P2-8).
pub const GAME_INTERACTION_TOOLS_MAX: usize = 64;
/// Maximum unseen-content markers in one game (P2-12).
pub const GAME_MARKERS_MAX: usize = 1024;
/// Maximum lifetime window on a stat, in days.
pub const GAME_LIFETIME_DAYS_MAX: u32 = 36_500;
/// Maximum offer expiry window on a trigger, in days.
pub const GAME_OFFER_DAYS_MAX: u32 = 36_500;
/// Maximum RNG streams in one game.
pub const GAME_RNG_STREAMS_MAX: usize = 256;
/// Maximum scenes in one game.
pub const GAME_SCENES_MAX: usize = 1024;
/// Maximum slots in one clock (periods per day).
pub const GAME_SLOTS_MAX: usize = 64;
/// Maximum stats in one game.
pub const GAME_STATS_MAX: usize = 1024;
/// Maximum weighted tables in one game.
pub const GAME_TABLES_MAX: usize = 1024;
/// Maximum outcomes in one weighted table.
pub const GAME_TABLE_OUTCOMES_MAX: usize = 256;
/// Maximum table-draw nesting inside one effect transaction
/// (a drawn outcome's set may itself roll, bounded).
pub const GAME_TABLE_NESTING_MAX: u32 = 8;
/// Maximum authored reply delay on a thread interlude, in
/// milliseconds (24 hours of authored time).
pub const GAME_THREAD_DELAY_MS_MAX: u64 = 86_400_000;
/// Maximum messages in one thread.
pub const GAME_THREAD_MESSAGES_MAX: usize = 1024;
/// Maximum participants in one thread.
pub const GAME_THREAD_PARTICIPANTS_MAX: usize = 256;
/// Maximum threads in one game.
pub const GAME_THREADS_MAX: usize = 1024;
/// Maximum thresholds in one tier definition.
pub const GAME_TIER_THRESHOLDS_MAX: usize = 64;
/// Maximum triggers in one game.
pub const GAME_TRIGGERS_MAX: usize = 1024;
/// Maximum visual-state rows in one game.
pub const GAME_VISUAL_STATES_MAX: usize = 4096;
/// Maximum named values in one game.
pub const GAME_VALUES_MAX: usize = 1024;
/// Maximum ticks in one `game_simulate` run.
pub const GAME_SIM_TICKS_MAX: u64 = 10_000;
/// Maximum choice-log entries in one `game_simulate` run.
pub const GAME_SIM_LOG_MAX: usize = 10_000;
/// Twice the triangle area below which a triangle is degenerate,
/// in squared model units. Model coordinates are pixels at the
/// art's resolution, so this is far below any painted feature.
pub const TRIANGLE_AREA2_MIN: f64 = 1e-9;

// ---- A2/A3 completion families (G-10) ---------------------------

/// Maximum audio binding rows per project.
pub const AUDIO_BINDS_MAX: usize = 1024;
/// Maximum event markers on one audio track.
pub const AUDIO_MARKERS_MAX: usize = 4096;
/// Maximum audio tracks per project.
pub const AUDIO_TRACKS_MAX: usize = 256;
/// Maximum keyframe rows in one motion curve.
pub const KEYFRAMES_MAX: usize = 100_000;
/// Maximum motion clips per project.
pub const MOTIONS_MAX: usize = 256;
/// Maximum parameter inputs on one physics group.
pub const PHYSICS_INPUTS_MAX: usize = 64;
/// Maximum particles in one physics strand.
pub const PHYSICS_PARTICLES_MAX: usize = 1024;
/// Maximum physics groups per project.
pub const PHYSICS_GROUPS_MAX: usize = 256;
/// Maximum strands in one physics group.
pub const PHYSICS_STRANDS_MAX: usize = 256;
/// The tick bound shared by motion lengths, marker ticks, and
/// envelope ticks: one million ticks is days of runtime at any
/// plausible step rate, far past any authored clip.
pub const TICKS_MAX: u32 = 1_000_000;

// ---- shot-planning family (anime-studio intake) -----------------

/// Maximum shots per project (the production spec's bound).
pub const SHOTS_MAX: usize = 512;
/// Maximum frames in one shot: 24 × 600 (10 minutes at 24 fps,
/// the production spec's bound).
pub const SHOT_FRAMES_MAX: u32 = 14_400;
/// Maximum total frames in one `shot.compile` scene: 24 × 3600
/// (one hour at 24 fps). The compiled document expands every
/// frame, so the scene total is bounded, not just each shot.
pub const SHOT_SCENE_FRAMES_MAX: u32 = 86_400;

// ---- Actlab (D-943) bounds ---------------------------------------

/// Maximum bytes of one actlab document (act record, universe
/// snapshot, or rig snapshot) accepted by the actlab parsers.
pub const ACTLAB_TEXT_BYTES_MAX: usize = 1_048_576;
/// Maximum slug length, in bytes (the estate id bound).
pub const ACTLAB_SLUG_BYTES_MAX: usize = 64;
/// Maximum rigs one act record may target (and snapshots one
/// `act_validate` call may carry).
pub const ACTLAB_RIGS_MAX: usize = 8;
/// Maximum part entries in one act record.
pub const ACTLAB_PARTS_MAX: usize = 64;
/// Maximum state bindings in one act record.
pub const ACTLAB_BINDINGS_MAX: usize = 32;
/// Maximum source-document entries in one provenance record.
pub const ACTLAB_SOURCES_MAX: usize = 32;
/// Maximum record hashes in one provenance record.
pub const ACTLAB_HASHES_MAX: usize = 32;
/// Maximum parameters in one snapshot document.
pub const ACTLAB_SNAPSHOT_PARAMETERS_MAX: usize = 512;
/// Maximum part variants in one rig snapshot.
pub const ACTLAB_SNAPSHOT_PARTS_MAX: usize = 512;
