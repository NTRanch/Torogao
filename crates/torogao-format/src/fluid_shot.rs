//! The `fluid-shot` format: a declarative fluid-simulation shot
//! document, the cache manifest a bake emits for it, and the
//! fail-closed loader that refuses any cache that does not match
//! its shot (fluid-sim SPEC §2–§3, COMPARISON §4(b)/§8).
//!
//! Byte form and identity:
//!
//! - Both documents are written by the crate's one JSON writer
//!   ([`crate::jsonfmt::to_d_json`]), so there is no second
//!   canonicaliser. The **shot-spec hash** is the sha256 of the
//!   canonical shot bytes; the strict loaders accept only
//!   canonical bytes, so a document's file hash *is* its identity
//!   and any byte change is either refused or changes the hash.
//! - A collider binding cannot exist without a frozen animation
//!   hash: the field is required by the type (SPEC §1's law as
//!   data). An inline track is verified against that hash.
//! - The **artefact identity** of a bake is the sha256 over the
//!   cache file set (path, size, content hash of every file,
//!   sorted by path; SPEC §3.3 as adopted). Neither document has
//!   a path-to-cache, "latest", or rebake pointer: a manifest
//!   names its shot by hash and its files by hash, and a rebake
//!   is a new manifest with a new artefact hash.
//!
//! Refusals are typed [`FluidShotError`] values with stable
//! `TG-FLUID-*` codes; no path falls back to a partial load.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::jsonfmt::to_d_json;
use crate::limits::{ID_BYTES_MAX, INPUT_BYTES_MAX, NAME_BYTES_MAX, PATH_BYTES_MAX};

/// Format token of a shot document.
pub const SHOT_FORMAT_TOKEN: &str = "torogao-fluid-shot";
/// Format token of a cache manifest.
pub const MANIFEST_FORMAT_TOKEN: &str = "torogao-fluid-cache-manifest";
/// The one schema version both documents carry.
pub const FLUID_FORMAT_VERSION: u32 = 1;
/// Solver identities the loader accepts; anything else is refused.
pub const KNOWN_SOLVER_IDS: &[&str] = &["blender-mantaflow"];
/// Mantaflow cache types (Blender 5.3 enum values); anything else
/// is refused.
pub const KNOWN_CACHE_TYPES: &[&str] = &["REPLAY", "MODULAR", "ALL"];
/// Colliders per shot.
pub const COLLIDERS_MAX: usize = 64;
/// Keys per curve or track, and check frames per aiming block.
pub const CURVE_KEYS_MAX: usize = 4096;
/// Frames in a shot's range (inclusive count).
pub const FRAME_COUNT_MAX: u32 = 100_000;
/// Frames per second.
pub const FPS_MAX: u32 = 1000;
/// Domain resolution along its longest axis, in cells.
pub const RESOLUTION_CELLS_MAX: u32 = 2048;
/// Files in one cache manifest.
pub const CACHE_FILES_MAX: usize = 200_000;
/// Magnitude bound on every float field (metres, m/s, or solver
/// units).
pub const FLOAT_MAGNITUDE_MAX: f64 = 1e6;

/// A point or vector in the shot frame (Z-up, metres unless the
/// field name says otherwise).
pub type Vec3 = [f64; 3];

/// A `fluid-shot` document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FluidShot {
    /// Always [`SHOT_FORMAT_TOKEN`].
    pub format: String,
    /// Always [`FLUID_FORMAT_VERSION`].
    pub version: u32,
    /// Human name of the shot (not an identity; the hash is).
    pub name: String,
    pub frames: FrameRange,
    /// Explicit seed (SPEC §3.2). Recorded and hashed even when the
    /// solver consumes none (Mantaflow exposes no seed control).
    pub seed: u64,
    pub solver: SolverIdentity,
    /// Cache type is bake-path data: REPLAY-stepping and ALL-baking
    /// produce different surfaces for one shot (COMPARISON §4(b)).
    pub cache_type: CacheType,
    pub domain: Domain,
    pub source: SourceFixture,
    pub colliders: Vec<ColliderBinding>,
    pub solve: SolveParams,
    /// The contact-metric gate (COMPARISON §4(c)/§7), when the shot
    /// carries one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aiming_check: Option<AimingCheck>,
}

/// Inclusive frame range and frame rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameRange {
    pub start: u32,
    pub end: u32,
    pub fps: u32,
}

/// Solver identity and version string (for example `5.3.0`, the
/// Blender release the solver ships in).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SolverIdentity {
    pub id: SolverId,
    pub version: String,
}

/// Known solvers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SolverId {
    #[serde(rename = "blender-mantaflow")]
    BlenderMantaflow,
}

/// Mantaflow domain cache type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CacheType {
    #[serde(rename = "REPLAY")]
    Replay,
    #[serde(rename = "MODULAR")]
    Modular,
    #[serde(rename = "ALL")]
    All,
}

/// The simulation domain as an axis-aligned box.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Domain {
    pub center_m: Vec3,
    pub size_m: Vec3,
}

/// A mesh reference: a primitive (Blender's default tessellation
/// for that primitive) or an external mesh asset named by content
/// hash only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum MeshRef {
    Cylinder { radius_m: f64, depth_m: f64 },
    Sphere { radius_m: f64 },
    Cuboid { size_m: Vec3 },
    Asset { sha256: String },
}

/// The emission source: emitter mesh, direction fixture, gate, and
/// flow-multiplier curve. Initial velocity at a frame is the
/// direction fixture's unit vector times the multiplier there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceFixture {
    pub emitter: Emitter,
    pub direction: DirectionFixture,
    /// Activation on/off keys; a separate control from the
    /// multiplier (zero velocity still emits — SPEC §1).
    pub gate: Vec<GateKey>,
    pub flow_multiplier: ScalarCurve,
}

/// A static emitter placement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Emitter {
    pub mesh: MeshRef,
    pub location_m: Vec3,
    pub rotation_euler_rad: Vec3,
}

/// The two-point "from"/"to" direction fixture (SPEC §1, Ch.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectionFixture {
    pub from_m: Vec3,
    pub to_m: Vec3,
}

impl DirectionFixture {
    /// The normalised from→to vector. Call only on a validated
    /// shot: validation refuses a zero-length fixture.
    pub fn unit_vector(&self) -> Vec3 {
        let delta = [
            self.to_m[0] - self.from_m[0],
            self.to_m[1] - self.from_m[1],
            self.to_m[2] - self.from_m[2],
        ];
        let length = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
        assert!(length > 0.0, "validated fixtures have non-zero length");
        [delta[0] / length, delta[1] / length, delta[2] / length]
    }
}

/// One activation key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GateKey {
    pub frame: u32,
    pub active: bool,
}

/// Keyframe interpolation (`bezier` is Blender's default
/// auto-clamped Bézier).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Interpolation {
    Constant,
    Linear,
    Bezier,
}

/// A keyed scalar curve.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScalarCurve {
    pub interpolation: Interpolation,
    pub keys: Vec<ScalarKey>,
}

/// One flow-multiplier key, in metres per second.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScalarKey {
    pub frame: u32,
    pub value_m_per_s: f64,
}

/// A collider mesh bound to its frozen animation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColliderBinding {
    /// Unique within the shot; the aiming check names it.
    pub name: String,
    pub mesh: MeshRef,
    pub rotation_euler_rad: Vec3,
    pub animation: FrozenAnimation,
}

/// Frozen collider motion. `frozen_sha256` is required: with an
/// inline `track` it must equal [`track_sha256`] of that track;
/// without one it names an external frozen clip, which the bake
/// driver verifies against the clip it loads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrozenAnimation {
    pub frozen_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<LocationTrack>,
}

/// An inline location track (a static collider is one key).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocationTrack {
    pub interpolation: Interpolation,
    pub keys: Vec<LocationKey>,
}

/// One location key.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocationKey {
    pub frame: u32,
    pub location_m: Vec3,
}

/// Solve parameters. Viscosity and surface tension are in the
/// named solver's own units, not cross-engine absolutes
/// (COMPARISON §3's rheology caveat). Resolution is a shot field,
/// never a driver flag, so a multi-resolution study varies shots.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SolveParams {
    pub resolution_max_cells: u32,
    pub viscosity_solver_scaled: f64,
    pub surface_tension_solver_scaled: f64,
}

/// The contact-metric gate: at every check frame, the count of
/// surface vertices within `contact_radius_m` of the obstacle's
/// evaluated centre must be at least `min_near_vertices`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AimingCheck {
    /// Name of a collider in this shot.
    pub obstacle: String,
    pub contact_radius_m: f64,
    pub check_frames: Vec<u32>,
    pub min_near_vertices: u32,
}

/// The manifest a bake emits next to its cache files.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CacheManifest {
    /// Always [`MANIFEST_FORMAT_TOKEN`].
    pub format: String,
    /// Always [`FLUID_FORMAT_VERSION`].
    pub version: u32,
    /// sha256 of the canonical shot bytes this cache was baked from.
    pub shot_sha256: String,
    pub solver: SolverIdentity,
    pub cache_type: CacheType,
    pub seed: u64,
    pub frames: FrameRange,
    pub solve: SolveParams,
    /// Every cache file, sorted by path, paths unique.
    pub files: Vec<CacheFile>,
    /// [`file_set_sha256`] of `files`: the artefact identity.
    pub artefact_sha256: String,
}

/// One cache file: relative `/`-separated path, size, content hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CacheFile {
    pub path: String,
    pub size_bytes: u64,
    pub sha256: String,
}

impl CacheFile {
    /// Describes a file from its contents. Refuses an invalid path.
    pub fn from_contents(path: &str, contents: &[u8]) -> Result<CacheFile, FluidShotError> {
        validate_cache_path(path)?;
        let size_bytes = u64::try_from(contents.len()).map_err(|_| FluidShotError::Invalid {
            field: path.to_string(),
            reason: "file size does not fit in u64",
        })?;
        Ok(CacheFile {
            path: path.to_string(),
            size_bytes,
            sha256: sha256_hex(contents),
        })
    }
}

/// A shot that passed the strict loader, with its identity.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedShot {
    shot: FluidShot,
    sha256: String,
}

impl LoadedShot {
    pub fn shot(&self) -> &FluidShot {
        &self.shot
    }

    /// The shot-spec hash (sha256 of the canonical bytes).
    pub fn sha256(&self) -> &str {
        &self.sha256
    }
}

/// A shot and the manifest of a cache verified to belong to it.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedCache {
    shot: LoadedShot,
    manifest: CacheManifest,
}

impl LoadedCache {
    pub fn shot(&self) -> &LoadedShot {
        &self.shot
    }

    pub fn manifest(&self) -> &CacheManifest {
        &self.manifest
    }
}

/// Every refusal the format layer issues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FluidShotError {
    /// Input exceeds [`INPUT_BYTES_MAX`].
    InputTooLarge { size_bytes: usize },
    /// Not JSON, or not the document's shape (serde's detail).
    Malformed { detail: String },
    /// Wrong format token.
    FormatToken {
        expected: &'static str,
        found: String,
    },
    /// Unsupported schema version.
    Version { found: u32 },
    /// Solver id outside [`KNOWN_SOLVER_IDS`].
    UnknownSolver { found: String },
    /// Cache type outside [`KNOWN_CACHE_TYPES`].
    UnknownCacheType { found: String },
    /// A collider binding without a frozen animation hash (SPEC §1).
    ColliderUnfrozen { collider: String },
    /// An inline track does not hash to its binding's frozen hash.
    FrozenAnimationMismatch {
        collider: String,
        expected: String,
        found: String,
    },
    /// A field breaks a format rule.
    Invalid { field: String, reason: &'static str },
    /// Bytes parse and validate but are not the canonical form.
    NonCanonical { first_difference_offset: usize },
    /// The manifest names a different shot than the one supplied.
    ShotHashMismatch { manifest: String, shot: String },
    /// A manifest field disagrees with the shot it names.
    ManifestFieldMismatch { field: &'static str },
    /// The file set does not hash to the recorded artefact identity.
    ArtefactHashMismatch { recorded: String, computed: String },
}

impl FluidShotError {
    /// Stable machine-readable code.
    pub fn code(&self) -> &'static str {
        match self {
            FluidShotError::InputTooLarge { .. } => "TG-FLUID-INPUT-TOO-LARGE",
            FluidShotError::Malformed { .. } => "TG-FLUID-MALFORMED",
            FluidShotError::FormatToken { .. } => "TG-FLUID-FORMAT-TOKEN",
            FluidShotError::Version { .. } => "TG-FLUID-VERSION",
            FluidShotError::UnknownSolver { .. } => "TG-FLUID-UNKNOWN-SOLVER",
            FluidShotError::UnknownCacheType { .. } => "TG-FLUID-UNKNOWN-CACHE-TYPE",
            FluidShotError::ColliderUnfrozen { .. } => "TG-FLUID-COLLIDER-UNFROZEN",
            FluidShotError::FrozenAnimationMismatch { .. } => "TG-FLUID-FROZEN-ANIMATION-MISMATCH",
            FluidShotError::Invalid { .. } => "TG-FLUID-INVALID",
            FluidShotError::NonCanonical { .. } => "TG-FLUID-NON-CANONICAL",
            FluidShotError::ShotHashMismatch { .. } => "TG-FLUID-SHOT-HASH-MISMATCH",
            FluidShotError::ManifestFieldMismatch { .. } => "TG-FLUID-MANIFEST-FIELD-MISMATCH",
            FluidShotError::ArtefactHashMismatch { .. } => "TG-FLUID-ARTEFACT-HASH-MISMATCH",
        }
    }
}

impl fmt::Display for FluidShotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {:?}", self.code(), self)
    }
}

impl std::error::Error for FluidShotError {}

/// Strict shot loader: parses, validates, and requires the bytes to
/// be exactly the canonical emission. Returns the shot and its hash.
pub fn load_shot(bytes: &[u8]) -> Result<LoadedShot, FluidShotError> {
    let shot = parse_shot(bytes)?;
    let canonical = emit_shot(&shot)?;
    require_canonical(bytes, &canonical)?;
    Ok(LoadedShot {
        sha256: sha256_hex(canonical.as_bytes()),
        shot,
    })
}

/// Authoring entry point: accepts any JSON layout of a valid shot
/// and returns its canonical bytes (what [`load_shot`] accepts).
pub fn canonicalize_shot(bytes: &[u8]) -> Result<String, FluidShotError> {
    emit_shot(&parse_shot(bytes)?)
}

/// Validates a shot and writes its canonical form.
pub fn emit_shot(shot: &FluidShot) -> Result<String, FluidShotError> {
    validate_shot(shot)?;
    Ok(to_canonical(shot))
}

/// The hash an inline collider track must carry as its binding's
/// `frozen_sha256`: sha256 of the track's canonical JSON. Validates
/// the track's floats first, since the writer has no form for
/// non-finite values.
pub fn track_sha256(track: &LocationTrack) -> Result<String, FluidShotError> {
    validate_track("track", track)?;
    Ok(sha256_hex(to_canonical(track).as_bytes()))
}

/// The artefact identity of a cache file set: sha256 of the
/// canonical JSON array of `files`. Refuses unsorted or duplicate
/// paths, invalid paths, malformed hashes, and empty or oversize
/// sets.
pub fn file_set_sha256(files: &[CacheFile]) -> Result<String, FluidShotError> {
    validate_file_set(files)?;
    Ok(sha256_hex(to_canonical(&files).as_bytes()))
}

/// Builds the manifest for a bake of `shot` producing `files`
/// (sorted here by path; duplicates are refused).
pub fn build_manifest(
    shot: &LoadedShot,
    mut files: Vec<CacheFile>,
) -> Result<CacheManifest, FluidShotError> {
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let artefact_sha256 = file_set_sha256(&files)?;
    let source = shot.shot();
    Ok(CacheManifest {
        format: MANIFEST_FORMAT_TOKEN.to_string(),
        version: FLUID_FORMAT_VERSION,
        shot_sha256: shot.sha256().to_string(),
        solver: source.solver.clone(),
        cache_type: source.cache_type,
        seed: source.seed,
        frames: source.frames,
        solve: source.solve,
        files,
        artefact_sha256,
    })
}

/// Validates a manifest and writes its canonical form.
pub fn emit_manifest(manifest: &CacheManifest) -> Result<String, FluidShotError> {
    validate_manifest(manifest)?;
    Ok(to_canonical(manifest))
}

/// Strict manifest loader: parses, validates (including the
/// artefact hash over its file list), and requires canonical bytes.
pub fn load_manifest(bytes: &[u8]) -> Result<CacheManifest, FluidShotError> {
    let value = parse_value(bytes)?;
    check_format_token(&value, MANIFEST_FORMAT_TOKEN)?;
    check_known_enums(&value)?;
    let manifest: CacheManifest = serde_json::from_slice(bytes).map_err(malformed)?;
    let canonical = emit_manifest(&manifest)?;
    require_canonical(bytes, &canonical)?;
    Ok(manifest)
}

/// The fail-closed cache loader: loads both documents strictly and
/// refuses unless the manifest names exactly this shot (hash) and
/// repeats its solver, cache type, seed, frames, and solve
/// parameters.
pub fn load_cache(shot_bytes: &[u8], manifest_bytes: &[u8]) -> Result<LoadedCache, FluidShotError> {
    let shot = load_shot(shot_bytes)?;
    let manifest = load_manifest(manifest_bytes)?;
    if manifest.shot_sha256 != shot.sha256() {
        return Err(FluidShotError::ShotHashMismatch {
            manifest: manifest.shot_sha256.clone(),
            shot: shot.sha256().to_string(),
        });
    }
    let source = shot.shot();
    let field = if manifest.solver != source.solver {
        Some("solver")
    } else if manifest.cache_type != source.cache_type {
        Some("cache_type")
    } else if manifest.seed != source.seed {
        Some("seed")
    } else if manifest.frames != source.frames {
        Some("frames")
    } else if manifest.solve != source.solve {
        Some("solve")
    } else {
        None
    };
    if let Some(field) = field {
        return Err(FluidShotError::ManifestFieldMismatch { field });
    }
    Ok(LoadedCache { shot, manifest })
}

/// Checks that the files actually present (described by the caller
/// from disk) are exactly the manifest's artefact.
pub fn verify_file_set(
    manifest: &CacheManifest,
    present: &[CacheFile],
) -> Result<(), FluidShotError> {
    let mut sorted = present.to_vec();
    sorted.sort_by(|a, b| a.path.cmp(&b.path));
    let computed = file_set_sha256(&sorted)?;
    if computed != manifest.artefact_sha256 {
        return Err(FluidShotError::ArtefactHashMismatch {
            recorded: manifest.artefact_sha256.clone(),
            computed,
        });
    }
    Ok(())
}

// ---- private machinery ----

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn to_canonical<T: Serialize + ?Sized>(document: &T) -> String {
    // These types have string keys and no maps of their own, so
    // conversion to a JSON value cannot fail.
    let value = serde_json::to_value(document).expect("fluid-shot types serialize to JSON");
    to_d_json(&value)
}

fn malformed(error: serde_json::Error) -> FluidShotError {
    FluidShotError::Malformed {
        detail: error.to_string(),
    }
}

fn parse_value(bytes: &[u8]) -> Result<Value, FluidShotError> {
    if bytes.len() > INPUT_BYTES_MAX {
        return Err(FluidShotError::InputTooLarge {
            size_bytes: bytes.len(),
        });
    }
    serde_json::from_slice(bytes).map_err(malformed)
}

fn parse_shot(bytes: &[u8]) -> Result<FluidShot, FluidShotError> {
    let value = parse_value(bytes)?;
    check_format_token(&value, SHOT_FORMAT_TOKEN)?;
    check_known_enums(&value)?;
    check_colliders_frozen(&value)?;
    // Deserialize from the bytes, not the value: the value has
    // already collapsed duplicate keys, the byte parser refuses them.
    serde_json::from_slice(bytes).map_err(malformed)
}

fn require_canonical(bytes: &[u8], canonical: &str) -> Result<(), FluidShotError> {
    if bytes == canonical.as_bytes() {
        return Ok(());
    }
    let first_difference_offset = bytes
        .iter()
        .zip(canonical.as_bytes())
        .position(|(a, b)| a != b)
        .unwrap_or(bytes.len().min(canonical.len()));
    Err(FluidShotError::NonCanonical {
        first_difference_offset,
    })
}

fn check_format_token(value: &Value, expected: &'static str) -> Result<(), FluidShotError> {
    match value.get("format") {
        Some(Value::String(found)) if found == expected => Ok(()),
        Some(Value::String(found)) => Err(FluidShotError::FormatToken {
            expected,
            found: found.clone(),
        }),
        _ => Err(FluidShotError::FormatToken {
            expected,
            found: String::new(),
        }),
    }
}

/// Typed refusals for unknown enum values, ahead of serde (whose
/// error would only be a message). Missing or non-string values are
/// left to serde's shape error.
fn check_known_enums(value: &Value) -> Result<(), FluidShotError> {
    if let Some(Value::String(found)) = value.pointer("/solver/id") {
        if !KNOWN_SOLVER_IDS.contains(&found.as_str()) {
            return Err(FluidShotError::UnknownSolver {
                found: found.clone(),
            });
        }
    }
    if let Some(Value::String(found)) = value.get("cache_type") {
        if !KNOWN_CACHE_TYPES.contains(&found.as_str()) {
            return Err(FluidShotError::UnknownCacheType {
                found: found.clone(),
            });
        }
    }
    Ok(())
}

/// SPEC §1 at the format layer: every collider binding must carry a
/// frozen animation hash, refused by name before shape parsing.
fn check_colliders_frozen(value: &Value) -> Result<(), FluidShotError> {
    let Some(Value::Array(colliders)) = value.get("colliders") else {
        return Ok(());
    };
    for (index, collider) in colliders.iter().enumerate() {
        if let Some(Value::String(_)) = collider.pointer("/animation/frozen_sha256") {
            continue;
        }
        let name = match collider.get("name") {
            Some(Value::String(name)) => name.clone(),
            _ => format!("colliders[{index}]"),
        };
        return Err(FluidShotError::ColliderUnfrozen { collider: name });
    }
    Ok(())
}

fn invalid(field: impl Into<String>, reason: &'static str) -> FluidShotError {
    FluidShotError::Invalid {
        field: field.into(),
        reason,
    }
}

fn check_float(field: &str, value: f64) -> Result<(), FluidShotError> {
    if !value.is_finite() {
        return Err(invalid(field, "float is not finite"));
    }
    if value.abs() > FLOAT_MAGNITUDE_MAX {
        return Err(invalid(
            field,
            "float magnitude exceeds FLOAT_MAGNITUDE_MAX",
        ));
    }
    Ok(())
}

fn check_positive(field: &str, value: f64) -> Result<(), FluidShotError> {
    check_float(field, value)?;
    if value <= 0.0 {
        return Err(invalid(field, "must be greater than zero"));
    }
    Ok(())
}

fn check_non_negative(field: &str, value: f64) -> Result<(), FluidShotError> {
    check_float(field, value)?;
    if value < 0.0 {
        return Err(invalid(field, "must not be negative"));
    }
    Ok(())
}

fn check_vec3(field: &str, value: &Vec3) -> Result<(), FluidShotError> {
    for (axis, component) in value.iter().enumerate() {
        check_float(&format!("{field}[{axis}]"), *component)?;
    }
    Ok(())
}

fn check_hash(field: &str, text: &str) -> Result<(), FluidShotError> {
    let well_formed = text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if !well_formed {
        return Err(invalid(field, "not a lowercase hex sha256"));
    }
    Ok(())
}

fn check_text(field: &str, text: &str, bytes_max: usize) -> Result<(), FluidShotError> {
    if text.is_empty() || text.len() > bytes_max {
        return Err(invalid(field, "empty or over its byte limit"));
    }
    if text.chars().any(char::is_control) {
        return Err(invalid(field, "contains a control character"));
    }
    Ok(())
}

/// Frames must be non-empty, bounded, and strictly increasing.
fn check_frames_increasing(field: &str, frames: &[u32]) -> Result<(), FluidShotError> {
    if frames.is_empty() || frames.len() > CURVE_KEYS_MAX {
        return Err(invalid(field, "needs 1..=CURVE_KEYS_MAX keys"));
    }
    if frames.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(invalid(field, "key frames must strictly increase"));
    }
    Ok(())
}

fn validate_frames(frames: &FrameRange) -> Result<(), FluidShotError> {
    if frames.start > frames.end {
        return Err(invalid("frames", "start is after end"));
    }
    if frames.end - frames.start >= FRAME_COUNT_MAX {
        return Err(invalid("frames", "range exceeds FRAME_COUNT_MAX"));
    }
    if frames.fps == 0 || frames.fps > FPS_MAX {
        return Err(invalid("frames.fps", "must be 1..=FPS_MAX"));
    }
    Ok(())
}

fn validate_mesh(field: &str, mesh: &MeshRef) -> Result<(), FluidShotError> {
    match mesh {
        MeshRef::Cylinder { radius_m, depth_m } => {
            check_positive(&format!("{field}.radius_m"), *radius_m)?;
            check_positive(&format!("{field}.depth_m"), *depth_m)
        }
        MeshRef::Sphere { radius_m } => check_positive(&format!("{field}.radius_m"), *radius_m),
        MeshRef::Cuboid { size_m } => {
            for (axis, extent) in size_m.iter().enumerate() {
                check_positive(&format!("{field}.size_m[{axis}]"), *extent)?;
            }
            Ok(())
        }
        MeshRef::Asset { sha256 } => check_hash(&format!("{field}.sha256"), sha256),
    }
}

fn validate_track(field: &str, track: &LocationTrack) -> Result<(), FluidShotError> {
    let frames: Vec<u32> = track.keys.iter().map(|key| key.frame).collect();
    check_frames_increasing(&format!("{field}.keys"), &frames)?;
    for (index, key) in track.keys.iter().enumerate() {
        check_vec3(
            &format!("{field}.keys[{index}].location_m"),
            &key.location_m,
        )?;
    }
    Ok(())
}

fn validate_source(source: &SourceFixture) -> Result<(), FluidShotError> {
    validate_mesh("source.emitter.mesh", &source.emitter.mesh)?;
    check_vec3("source.emitter.location_m", &source.emitter.location_m)?;
    check_vec3(
        "source.emitter.rotation_euler_rad",
        &source.emitter.rotation_euler_rad,
    )?;
    check_vec3("source.direction.from_m", &source.direction.from_m)?;
    check_vec3("source.direction.to_m", &source.direction.to_m)?;
    if source.direction.from_m == source.direction.to_m {
        return Err(invalid("source.direction", "from and to coincide"));
    }
    let gate_frames: Vec<u32> = source.gate.iter().map(|key| key.frame).collect();
    check_frames_increasing("source.gate", &gate_frames)?;
    let curve = &source.flow_multiplier;
    let curve_frames: Vec<u32> = curve.keys.iter().map(|key| key.frame).collect();
    check_frames_increasing("source.flow_multiplier.keys", &curve_frames)?;
    for (index, key) in curve.keys.iter().enumerate() {
        check_float(
            &format!("source.flow_multiplier.keys[{index}].value_m_per_s"),
            key.value_m_per_s,
        )?;
    }
    Ok(())
}

fn validate_collider(index: usize, collider: &ColliderBinding) -> Result<(), FluidShotError> {
    let field = format!("colliders[{index}]");
    check_text(&format!("{field}.name"), &collider.name, NAME_BYTES_MAX)?;
    validate_mesh(&format!("{field}.mesh"), &collider.mesh)?;
    check_vec3(
        &format!("{field}.rotation_euler_rad"),
        &collider.rotation_euler_rad,
    )?;
    let animation = &collider.animation;
    if animation.frozen_sha256.is_empty() {
        return Err(FluidShotError::ColliderUnfrozen {
            collider: collider.name.clone(),
        });
    }
    check_hash(
        &format!("{field}.animation.frozen_sha256"),
        &animation.frozen_sha256,
    )?;
    if let Some(track) = &animation.track {
        validate_track(&format!("{field}.animation.track"), track)?;
        let found = sha256_hex(to_canonical(track).as_bytes());
        if found != animation.frozen_sha256 {
            return Err(FluidShotError::FrozenAnimationMismatch {
                collider: collider.name.clone(),
                expected: animation.frozen_sha256.clone(),
                found,
            });
        }
    }
    Ok(())
}

fn validate_solve(solve: &SolveParams) -> Result<(), FluidShotError> {
    if solve.resolution_max_cells == 0 || solve.resolution_max_cells > RESOLUTION_CELLS_MAX {
        return Err(invalid(
            "solve.resolution_max_cells",
            "must be 1..=RESOLUTION_CELLS_MAX",
        ));
    }
    check_non_negative(
        "solve.viscosity_solver_scaled",
        solve.viscosity_solver_scaled,
    )?;
    check_non_negative(
        "solve.surface_tension_solver_scaled",
        solve.surface_tension_solver_scaled,
    )
}

fn validate_solver(solver: &SolverIdentity) -> Result<(), FluidShotError> {
    check_text("solver.version", &solver.version, ID_BYTES_MAX)?;
    if !solver.version.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(invalid("solver.version", "must be printable ASCII"));
    }
    Ok(())
}

fn validate_aiming(shot: &FluidShot, check: &AimingCheck) -> Result<(), FluidShotError> {
    if !shot.colliders.iter().any(|c| c.name == check.obstacle) {
        return Err(invalid(
            "aiming_check.obstacle",
            "names no collider in this shot",
        ));
    }
    check_positive("aiming_check.contact_radius_m", check.contact_radius_m)?;
    check_frames_increasing("aiming_check.check_frames", &check.check_frames)?;
    let in_range = |frame: &u32| (shot.frames.start..=shot.frames.end).contains(frame);
    if !check.check_frames.iter().all(in_range) {
        return Err(invalid(
            "aiming_check.check_frames",
            "frame outside the shot range",
        ));
    }
    if check.min_near_vertices == 0 {
        return Err(invalid(
            "aiming_check.min_near_vertices",
            "a zero threshold always passes",
        ));
    }
    Ok(())
}

fn validate_shot(shot: &FluidShot) -> Result<(), FluidShotError> {
    if shot.format != SHOT_FORMAT_TOKEN {
        return Err(FluidShotError::FormatToken {
            expected: SHOT_FORMAT_TOKEN,
            found: shot.format.clone(),
        });
    }
    if shot.version != FLUID_FORMAT_VERSION {
        return Err(FluidShotError::Version {
            found: shot.version,
        });
    }
    check_text("name", &shot.name, NAME_BYTES_MAX)?;
    validate_frames(&shot.frames)?;
    validate_solver(&shot.solver)?;
    check_vec3("domain.center_m", &shot.domain.center_m)?;
    for (axis, extent) in shot.domain.size_m.iter().enumerate() {
        check_positive(&format!("domain.size_m[{axis}]"), *extent)?;
    }
    validate_source(&shot.source)?;
    if shot.colliders.len() > COLLIDERS_MAX {
        return Err(invalid("colliders", "more than COLLIDERS_MAX"));
    }
    for (index, collider) in shot.colliders.iter().enumerate() {
        validate_collider(index, collider)?;
        if shot.colliders[..index]
            .iter()
            .any(|c| c.name == collider.name)
        {
            return Err(invalid(
                format!("colliders[{index}].name"),
                "duplicate name",
            ));
        }
    }
    validate_solve(&shot.solve)?;
    if let Some(check) = &shot.aiming_check {
        validate_aiming(shot, check)?;
    }
    Ok(())
}

fn validate_cache_path(path: &str) -> Result<(), FluidShotError> {
    if path.is_empty() || path.len() > PATH_BYTES_MAX {
        return Err(invalid(path, "cache path empty or over PATH_BYTES_MAX"));
    }
    if !path.bytes().all(|b| b.is_ascii_graphic() && b != b'\\') {
        return Err(invalid(
            path,
            "cache path must be printable ASCII without '\\'",
        ));
    }
    let bad_component = path
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..");
    if bad_component {
        return Err(invalid(
            path,
            "cache path must be relative with no empty, '.' or '..' part",
        ));
    }
    Ok(())
}

fn validate_file_set(files: &[CacheFile]) -> Result<(), FluidShotError> {
    if files.is_empty() || files.len() > CACHE_FILES_MAX {
        return Err(invalid("files", "needs 1..=CACHE_FILES_MAX files"));
    }
    for (index, file) in files.iter().enumerate() {
        validate_cache_path(&file.path)?;
        check_hash(&format!("files[{index}].sha256"), &file.sha256)?;
    }
    if files.windows(2).any(|pair| pair[0].path >= pair[1].path) {
        return Err(invalid("files", "paths must be unique and sorted"));
    }
    Ok(())
}

fn validate_manifest(manifest: &CacheManifest) -> Result<(), FluidShotError> {
    if manifest.format != MANIFEST_FORMAT_TOKEN {
        return Err(FluidShotError::FormatToken {
            expected: MANIFEST_FORMAT_TOKEN,
            found: manifest.format.clone(),
        });
    }
    if manifest.version != FLUID_FORMAT_VERSION {
        return Err(FluidShotError::Version {
            found: manifest.version,
        });
    }
    check_hash("shot_sha256", &manifest.shot_sha256)?;
    validate_solver(&manifest.solver)?;
    validate_frames(&manifest.frames)?;
    validate_solve(&manifest.solve)?;
    check_hash("artefact_sha256", &manifest.artefact_sha256)?;
    let computed = file_set_sha256(&manifest.files)?;
    if computed != manifest.artefact_sha256 {
        return Err(FluidShotError::ArtefactHashMismatch {
            recorded: manifest.artefact_sha256.clone(),
            computed,
        });
    }
    Ok(())
}
