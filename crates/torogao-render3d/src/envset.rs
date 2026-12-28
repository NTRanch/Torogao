//! env-set/1: parametric environment sets — the factory
//! `environment` class's 3D profile (Route E's set profile;
//! design of record: `environments-route-20261130/DESIGN.md`).
//!
//! An environment is *data*: one JSON document carrying a
//! piece list (shape, transform, material, toon binding),
//! the light rig, the camera and the render size. The
//! loader validates the document fail-closed and builds the
//! engine's [`ArcScene`] from it, reusing the arc set's
//! procedural primitives and its Blender-space authoring
//! conventions (positions/rotations are Blender space; the
//! builders convert to glTF exactly as `setscene` does).
//! Identical document ⇒ identical scene ⇒ identical frame
//! (the engine's determinism contract, witnessed per run
//! by the env-still bin's twin render).
//!
//! The unify discipline (BG-UNIFY-1, transposed): a frozen
//! set's pieces all carry a toon binding, so the room
//! shades by the same ramp and rig as the character in the
//! same pass. The legacy (unbound) path exists for the
//! arc's scenes and as this profile's control — never in a
//! frozen package.
//!
//! # The format of record: `env-set/2` (reconciled
//! 2026-12-10)
//!
//! The string `env-set/1` named two incompatible schemas —
//! this loader's parametric *document* and blosm's measured
//! *geometry package* (a `pieces.json` whose pieces carry
//! `layer`, `positions`, `faces`, `edges`, `anchors`,
//! `tags`) — and the collision cost a fold gate its special
//! (b) leg (FOLDS.md Fold 9). The reconciliation record
//! (ENV-SET-RECONCILIATION.md, gumroad decisions workspace)
//! rules `env-set/2` the format of record: **one document
//! grammar, two piece kinds** — a piece carrying `shape` is
//! parametric (this loader's original grammar, unchanged);
//! a piece carrying `positions` is measured geometry (the
//! package grammar, unchanged), built by
//! [`build_geometry_set_piece`]. A piece carrying both or
//! neither is refused by name, and piece names must be
//! unique across a `/2` document (level composition cites
//! pieces by name).
//!
//! Legacy discipline — no silent breakage: `env-set/1`
//! documents load exactly as before; `env-set/1` or
//! `env-set/2` geometry documents load through
//! [`crate::envpkg`] (or [`parse_geometry_document`] for
//! the bare document) and, fed here directly, fail with a
//! typed error naming the package profile and the remedy —
//! never the bare `unknown field 'layer'` refusal; an
//! `env-set-manifest/1` document fed here fails with a
//! typed error naming it as a package manifest. A
//! geometry-only `/2` document with no scene block is
//! package-grade data and is refused here by name, with
//! the same remedies; the `env-set-convert` bin bakes a
//! declared survey scene block into such a document.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::RenderError;
use crate::math::{Mat4, V3};
use crate::setscene::{
    ArcScene, DirectionalLight, SetMaterial, SetPiece, SetToon, convert_geometry, cube_indices,
    cube_normals, cube_positions, cylinder, piece_matrix, torus, uv_sphere,
};

/// The document format this loader accepts.
pub const ENV_SET_FORMAT: &str = "env-set/1";

/// The reconciled format of record (2026-12-10): one
/// document grammar, parametric and geometry pieces.
pub const ENV_SET_FORMAT_V2: &str = "env-set/2";

/// The package manifest format — names the manifest, not
/// a scene document; ruled unchanged by the reconciliation
/// (it never collided).
pub const ENV_SET_MANIFEST_FORMAT: &str = "env-set-manifest/1";

/// The declared default material for geometry pieces that
/// carry no authored `material` (the plate-lens precedent:
/// a named constant, not a hidden choice). Matte mid-grey
/// on the legacy shading path; never a registry toon ID,
/// which would fabricate authorship.
pub const SURVEY_DEFAULT_ALBEDO: [f32; 3] = [0.45, 0.45, 0.45];
pub const SURVEY_DEFAULT_ROUGHNESS: f32 = 0.9;

/// Material IDs that are character anatomy, not materials:
/// 1 is the face (painted-SDF branch), 2 is hair (sphere-
/// map branch). A set piece bound to either is refused by
/// name — the registry law of the class design.
pub const CHARACTER_ONLY_IDS: [u8; 2] = [1, 2];

/// Whether the shared ramp registry allows this ID on a
/// set piece (IDs run 0..=15; 1 and 2 are character-only).
pub fn registry_allows_set_piece(material_id: u8) -> bool {
    material_id <= 15 && !CHARACTER_ONLY_IDS.contains(&material_id)
}

/// The plate camera's tangents (the arc scene's lens), the
/// default when a document declares no lens of its own.
pub(crate) const PLATE_TAN_HALF_X: f64 = 0.4 / 1.444_444_417_953_491_2;
pub(crate) const PLATE_TAN_HALF_Y: f64 = 0.5 / 1.444_444_417_953_491_2;

/// A loaded environment: the engine scene plus the
/// document-level values the caller still needs (the
/// render size, and the light record's `warm_cool`, which
/// rides the scene's toon settings rather than the scene).
#[derive(Debug)]
pub struct EnvScene {
    pub scene: ArcScene,
    pub env_id: String,
    pub render_width: u32,
    pub render_height: u32,
    pub warm_cool: f32,
    /// The geometry pieces' authored data (package-profile
    /// fields), in document order — empty for a
    /// parametric-only document. Carried so consumers that
    /// cite pieces by name (level composition, set
    /// anchors) read the same load the renderer drew.
    pub geometry_pieces: Vec<GeometryPieceData>,
}

/// One measured-geometry piece's authored data, exactly as
/// the package grammar declares it: positions in the
/// authored frame (TM — x east, y north, z up, metres),
/// `height_offset` the emitter-side shift already applied
/// to those positions (provenance; never re-applied).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeometryPieceData {
    pub name: String,
    pub layer: String,
    pub height_offset: f64,
    pub positions: Vec<[f64; 3]>,
    pub faces: Vec<Vec<u32>>,
    pub edges: Vec<[u32; 2]>,
    pub anchors: Vec<GeometryAnchor>,
    pub tags: BTreeMap<String, String>,
}

/// A named point on a geometry piece, in authored frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeometryAnchor {
    pub name: String,
    pub position: [f64; 3],
}

/// A parsed geometry document (a package's `pieces.json`,
/// or a geometry-only `env-set/2` document): the data
/// route's result, before any scene building.
pub struct GeometryDocument {
    pub env_id: String,
    pub format: String,
    pub pieces: Vec<GeometryPieceData>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EnvDoc {
    format: String,
    env_id: String,
    render: RenderSpec,
    camera_gltf: CameraSpec,
    lights: LightSpec,
    lens: Option<LensSpec>,
    pieces: Vec<PieceSpec>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenderSpec {
    width: u32,
    height: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CameraSpec {
    eye: [f64; 3],
    target: [f64; 3],
    up: [f64; 3],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LightSpec {
    sun_to_light_gltf: [f64; 3],
    sun_energy: f64,
    fill_to_light_gltf: [f64; 3],
    fill_energy: f64,
    world: [f64; 3],
    warm_cool: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LensSpec {
    tan_half_x: f64,
    tan_half_y: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PieceSpec {
    name: String,
    shape: String,
    /// Blender space (the setscene convention).
    position: [f64; 3],
    /// Euler XYZ, degrees (converted at load).
    rotation_deg: Option<[f64; 3]>,
    /// Per-shape meaning: box = half-extents; cylinder =
    /// (radius, radius, half-depth); sphere = radii;
    /// torus = (major R, R, R) with `tube_ratio`.
    scale: [f64; 3],
    /// Torus only: tube radius as a fraction of the major
    /// radius.
    tube_ratio: Option<f64>,
    material: MaterialSpec,
    toon: Option<ToonSpec>,
    /// Visibility window (plate frames); default: always.
    frames: Option<[u32; 2]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MaterialSpec {
    /// Linear-space albedo.
    albedo: [f32; 3],
    roughness: f32,
    emission: Option<[f32; 3]>,
    emission_strength: Option<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToonSpec {
    material_id: u8,
    ao: f32,
    spec: f32,
    metal: f32,
    /// Inverted-hull outline (P4): width in metres and
    /// linear ink colour. Absent = no outline, the
    /// pre-P4 document behaviour.
    #[serde(default)]
    outline_width: f32,
    #[serde(default)]
    outline_color: [f32; 3],
}

/// The `env-set/2` document shape: the scene block is
/// optional at parse time (its presence rules are the
/// reconciled grammar's, enforced in `build_scene2`), and
/// pieces dispatch per piece on `shape` vs `positions`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EnvDoc2 {
    format: String,
    env_id: String,
    render: Option<RenderSpec>,
    camera_gltf: Option<CameraSpec>,
    lights: Option<LightSpec>,
    lens: Option<LensSpec>,
    pieces: Vec<serde_json::Value>,
}

/// The measured-geometry piece grammar (the package
/// profile's piece, verbatim, plus the optional authored
/// `material` / `toon` the reconciled grammar admits).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GeometryPieceSpec {
    name: String,
    layer: String,
    height_offset: f64,
    positions: Vec<[f64; 3]>,
    faces: Vec<Vec<u32>>,
    edges: Vec<[u32; 2]>,
    anchors: Vec<AnchorSpec>,
    tags: BTreeMap<String, String>,
    material: Option<MaterialSpec>,
    toon: Option<ToonSpec>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnchorSpec {
    name: String,
    position: [f64; 3],
}

fn doc_err(detail: impl std::fmt::Display) -> RenderError {
    RenderError::Document(format!("env-set: {detail}"))
}

fn finite3(v: [f64; 3]) -> bool {
    v.iter().all(|c| c.is_finite())
}

fn unit(v: [f64; 3], what: &str) -> Result<V3, RenderError> {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if !len.is_finite() || len < 1e-9 {
        return Err(doc_err(format!("{what} direction is degenerate")));
    }
    Ok(V3::new(v[0] / len, v[1] / len, v[2] / len))
}

/// World -> camera view matrix for an eye/target/up camera
/// (glTF space, camera looks along its -Z). The same math
/// the toon-still bin carries; kept here so scene-building
/// callers share one implementation.
pub fn view_matrix(eye: [f64; 3], target: [f64; 3], up: [f64; 3]) -> Mat4 {
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let normalized = |a: [f64; 3]| {
        let len = dot(a, a).sqrt();
        [a[0] / len, a[1] / len, a[2] / len]
    };
    let forward = normalized(sub(target, eye));
    let right = normalized(cross(forward, up));
    let true_up = cross(right, forward);
    Mat4::from_rows([
        [right[0], right[1], right[2], -dot(right, eye)],
        [true_up[0], true_up[1], true_up[2], -dot(true_up, eye)],
        [-forward[0], -forward[1], -forward[2], dot(forward, eye)],
        [0.0, 0.0, 0.0, 1.0],
    ])
}

/// Validate a material spec (shared by parametric and
/// geometry pieces; the ranges are this loader's, applied
/// identically to both kinds).
fn build_material(m: &MaterialSpec, name: &str) -> Result<SetMaterial, RenderError> {
    if m.albedo.iter().any(|c| !(0.0..=1.5).contains(c)) {
        return Err(doc_err(format!(
            "piece {name}: albedo components outside 0..=1.5"
        )));
    }
    if !(0.0..=1.0).contains(&m.roughness) {
        return Err(doc_err(format!("piece {name}: roughness outside 0..=1")));
    }
    let emission_strength = m.emission_strength.unwrap_or(0.0);
    if !(0.0..=16.0).contains(&emission_strength) {
        return Err(doc_err(format!(
            "piece {name}: emission_strength outside 0..=16"
        )));
    }
    Ok(SetMaterial {
        albedo: m.albedo,
        roughness: m.roughness,
        emission: m.emission.unwrap_or([0.0; 3]),
        emission_strength,
    })
}

/// Validate a toon binding (shared by both piece kinds;
/// the registry law is [`registry_allows_set_piece`]).
fn build_toon(t: &ToonSpec, name: &str) -> Result<SetToon, RenderError> {
    if !registry_allows_set_piece(t.material_id) {
        let reason = if t.material_id > 15 {
            "outside the registry's 0..=15"
        } else {
            "character-only (1 = face, 2 = hair are anatomy, not materials)"
        };
        return Err(doc_err(format!(
            "piece {name}: material_id {} refused — {reason}",
            t.material_id
        )));
    }
    for (what, v) in [("ao", t.ao), ("spec", t.spec), ("metal", t.metal)] {
        if !(0.0..=1.0).contains(&v) {
            return Err(doc_err(format!("piece {name}: toon {what} outside 0..=1")));
        }
    }
    // Outline (P4): the width bound is the character
    // contract's own (ToonSettings, 0..=0.05 m); the ink
    // colour is a linear RGB in 0..=1 per channel.
    if !(0.0..=0.05).contains(&t.outline_width) {
        return Err(doc_err(format!(
            "piece {name}: toon outline_width outside 0..=0.05"
        )));
    }
    if t.outline_color.iter().any(|c| !(0.0..=1.0).contains(c)) {
        return Err(doc_err(format!(
            "piece {name}: toon outline_color channel outside 0..=1"
        )));
    }
    Ok(SetToon {
        material_id: t.material_id,
        ao: t.ao,
        spec: t.spec,
        metal: t.metal,
        outline_width: t.outline_width,
        outline_color: t.outline_color,
    })
}

fn build_piece(spec: &PieceSpec) -> Result<SetPiece, RenderError> {
    let name = spec.name.as_str();
    if !finite3(spec.position) {
        return Err(doc_err(format!("piece {name}: position is not finite")));
    }
    if !finite3(spec.scale) || spec.scale.iter().any(|c| *c <= 0.0) {
        return Err(doc_err(format!(
            "piece {name}: scale components must be positive and finite"
        )));
    }
    let rotation = spec.rotation_deg.unwrap_or([0.0; 3]);
    if !finite3(rotation) {
        return Err(doc_err(format!("piece {name}: rotation is not finite")));
    }
    if spec.shape != "torus" && spec.tube_ratio.is_some() {
        return Err(doc_err(format!("piece {name}: tube_ratio is torus-only")));
    }
    // Procedural primitives, generated at unit size and
    // shaped by the piece matrix (the arc's convention).
    let (positions, normals, indices) = match spec.shape.as_str() {
        "box" => {
            let (p, n) = convert_geometry(&cube_positions(), &cube_normals());
            (p, n, cube_indices())
        }
        "cylinder" => {
            let (p, n, i) = cylinder(1.0, 2.0, 48);
            let (p, n) = convert_geometry(&p, &n);
            (p, n, i)
        }
        "sphere" => {
            let (p, n, i) = uv_sphere(48, 24);
            let (p, n) = convert_geometry(&p, &n);
            (p, n, i)
        }
        "torus" => {
            let tube = spec.tube_ratio.unwrap_or(0.1);
            if !(0.0..1.0).contains(&tube) {
                return Err(doc_err(format!(
                    "piece {name}: tube_ratio {tube} outside 0..1"
                )));
            }
            let (p, n, i) = torus(1.0, tube, 64, 16);
            let (p, n) = convert_geometry(&p, &n);
            (p, n, i)
        }
        other => {
            return Err(doc_err(format!(
                "piece {name}: unknown shape {other:?} (box|cylinder|sphere|torus)"
            )));
        }
    };
    let material = build_material(&spec.material, name)?;
    let toon = match &spec.toon {
        Some(t) => Some(build_toon(t, name)?),
        None => None,
    };
    let deg = std::f64::consts::PI / 180.0;
    let frames = spec.frames.unwrap_or([0, u32::MAX]);
    Ok(SetPiece {
        // SetPiece.name is &'static str (the arc's pieces
        // are compile-time literals). A document's names
        // are process-lifetime scene data — callers load
        // one document per run — so the loader leaks them
        // deliberately, bounded by the piece count.
        name: Box::leak(spec.name.clone().into_boxed_str()),
        positions,
        normals,
        indices,
        material,
        model: piece_matrix(
            spec.position,
            [rotation[0] * deg, rotation[1] * deg, rotation[2] * deg],
            spec.scale,
        ),
        is_toy: false,
        toon,
        visible_from: frames[0],
        visible_until: frames[1],
    })
}

/// Load and validate an env-set document (`env-set/1`
/// parametric documents, and `env-set/2` documents
/// carrying a scene block), building the engine scene.
/// Fail-closed: any violation is a typed error naming
/// the piece or field, never a default. Geometry
/// packages and manifests fail here with typed errors
/// naming the right route — see the module docs.
pub fn load_env_scene(bytes: &[u8]) -> Result<EnvScene, RenderError> {
    // Probe the format string ahead of the strict parse
    // so the reconciled routes (and the legacy collision)
    // answer by name. Anything the probe does not claim
    // falls through to the legacy parse, whose errors are
    // unchanged.
    if let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) {
        match value.get("format").and_then(|f| f.as_str()) {
            Some(ENV_SET_MANIFEST_FORMAT) => {
                return Err(doc_err(format!(
                    "{ENV_SET_MANIFEST_FORMAT:?} is a package manifest, not a scene \
                     document — load the package directory with load_env_package \
                     (crate::envpkg), which verifies the manifest before reading \
                     the geometry it cites"
                )));
            }
            Some(ENV_SET_FORMAT_V2) => {
                let doc: EnvDoc2 = serde_json::from_value(value)
                    .map_err(|e| doc_err(format!("env-set/2 document does not parse: {e}")))?;
                return build_scene2(doc);
            }
            Some(ENV_SET_FORMAT) => {
                // The legacy collision, answered by name:
                // a /1 document whose pieces carry measured
                // geometry is the package profile.
                let is_package = value
                    .get("pieces")
                    .and_then(|p| p.as_array())
                    .is_some_and(|pieces| pieces.iter().any(|p| p.get("positions").is_some()));
                if is_package {
                    return Err(doc_err(
                        "this env-set/1 document is a geometry package (its pieces \
                         carry positions — the package profile), not a parametric \
                         scene document: load it with load_env_package / \
                         parse_geometry_document (crate::envpkg), or convert it \
                         with env-set-convert, which bakes a survey scene block \
                         in as data",
                    ));
                }
            }
            _ => {}
        }
    }
    let doc: EnvDoc = serde_json::from_slice(bytes)
        .map_err(|e| doc_err(format!("document does not parse: {e}")))?;
    build_document(&doc)
}

/// The scene block's validations, shared by both document
/// grammars (render size, then the light record, in the
/// legacy order).
fn validate_scene_block(render: &RenderSpec, lights: &LightSpec) -> Result<(), RenderError> {
    if render.width == 0 || render.width > 4096 || render.height == 0 || render.height > 4096 {
        return Err(doc_err("render size outside 1..=4096"));
    }
    if !(0.0..=1.0).contains(&lights.warm_cool) {
        return Err(doc_err("lights.warm_cool outside 0..=1"));
    }
    for (what, e) in [
        ("sun_energy", lights.sun_energy),
        ("fill_energy", lights.fill_energy),
    ] {
        if !e.is_finite() || e < 0.0 {
            return Err(doc_err(format!("lights.{what} must be finite and >= 0")));
        }
    }
    if lights.world.iter().any(|c| !(0.0..=1.0).contains(c)) {
        return Err(doc_err("lights.world components outside 0..=1"));
    }
    Ok(())
}

fn lens_tangents(lens: Option<&LensSpec>) -> Result<(f64, f64), RenderError> {
    match lens {
        Some(l) => {
            if !finite3([l.tan_half_x, l.tan_half_y, 0.0])
                || l.tan_half_x <= 0.0
                || l.tan_half_y <= 0.0
            {
                return Err(doc_err("lens tangents must be positive and finite"));
            }
            Ok((l.tan_half_x, l.tan_half_y))
        }
        None => Ok((PLATE_TAN_HALF_X, PLATE_TAN_HALF_Y)),
    }
}

fn assemble_scene(
    camera: &CameraSpec,
    lights: &LightSpec,
    tan_half_x: f64,
    tan_half_y: f64,
    pieces: Vec<SetPiece>,
) -> Result<ArcScene, RenderError> {
    Ok(ArcScene {
        world: [
            lights.world[0] as f32,
            lights.world[1] as f32,
            lights.world[2] as f32,
        ],
        sun: DirectionalLight {
            to_light: unit(lights.sun_to_light_gltf, "sun")?,
            energy: lights.sun_energy as f32,
        },
        fill: DirectionalLight {
            to_light: unit(lights.fill_to_light_gltf, "fill")?,
            energy: lights.fill_energy as f32,
        },
        // ArcScene.view is the world -> camera matrix
        // (arc_scene_with stores camera_world.inverse();
        // the backend derives the camera position from it).
        view: view_matrix(camera.eye, camera.target, camera.up),
        tan_half_x,
        tan_half_y,
        near: 0.1,
        far: 1000.0,
        pieces,
        local_lights: Vec::new(),
    })
}

fn build_document(doc: &EnvDoc) -> Result<EnvScene, RenderError> {
    if doc.format != ENV_SET_FORMAT {
        return Err(doc_err(format!(
            "format {:?} is not {ENV_SET_FORMAT:?}",
            doc.format
        )));
    }
    if doc.pieces.is_empty() {
        return Err(doc_err(
            "piece list is empty — a set with no pieces is not a set",
        ));
    }
    validate_scene_block(&doc.render, &doc.lights)?;
    let mut pieces = Vec::with_capacity(doc.pieces.len());
    for spec in &doc.pieces {
        pieces.push(build_piece(spec)?);
    }
    let (tan_half_x, tan_half_y) = lens_tangents(doc.lens.as_ref())?;
    let scene = assemble_scene(
        &doc.camera_gltf,
        &doc.lights,
        tan_half_x,
        tan_half_y,
        pieces,
    )?;
    Ok(EnvScene {
        scene,
        env_id: doc.env_id.clone(),
        render_width: doc.render.width,
        render_height: doc.render.height,
        warm_cool: doc.lights.warm_cool as f32,
        geometry_pieces: Vec::new(),
    })
}

fn check_unique_names<'a>(names: impl Iterator<Item = &'a str>) -> Result<(), RenderError> {
    let mut seen = std::collections::BTreeSet::new();
    for name in names {
        if !seen.insert(name) {
            return Err(doc_err(format!(
                "piece name {name:?} appears more than once — piece names are \
                 cited by anchors and level composition and must be unique"
            )));
        }
    }
    Ok(())
}

fn build_scene2(doc: EnvDoc2) -> Result<EnvScene, RenderError> {
    if doc.format != ENV_SET_FORMAT_V2 {
        return Err(doc_err(format!(
            "format {:?} is not {ENV_SET_FORMAT_V2:?}",
            doc.format
        )));
    }
    if doc.env_id.is_empty() {
        return Err(doc_err("env-set/2 document has an empty env_id"));
    }
    if doc.pieces.is_empty() {
        return Err(doc_err(
            "piece list is empty — a set with no pieces is not a set",
        ));
    }
    enum Kind {
        Parametric(PieceSpec),
        Geometry(GeometryPieceSpec),
    }
    let mut kinds = Vec::with_capacity(doc.pieces.len());
    let mut any_parametric = false;
    for (i, raw) in doc.pieces.iter().enumerate() {
        let has_shape = raw.get("shape").is_some();
        let has_positions = raw.get("positions").is_some();
        match (has_shape, has_positions) {
            (true, true) => {
                return Err(doc_err(format!(
                    "piece #{i} carries both shape and positions — a piece is \
                     parametric or measured, never both"
                )));
            }
            (false, false) => {
                return Err(doc_err(format!(
                    "piece #{i} carries neither shape (parametric) nor positions \
                     (geometry) — there is no third piece kind"
                )));
            }
            (true, false) => {
                any_parametric = true;
                let spec: PieceSpec = serde_json::from_value(raw.clone())
                    .map_err(|e| doc_err(format!("parametric piece #{i} does not parse: {e}")))?;
                kinds.push(Kind::Parametric(spec));
            }
            (false, true) => {
                let spec: GeometryPieceSpec = serde_json::from_value(raw.clone())
                    .map_err(|e| doc_err(format!("geometry piece #{i} does not parse: {e}")))?;
                kinds.push(Kind::Geometry(spec));
            }
        }
    }
    check_unique_names(kinds.iter().map(|k| match k {
        Kind::Parametric(p) => p.name.as_str(),
        Kind::Geometry(g) => g.name.as_str(),
    }))?;
    // The scene block: required in full when any
    // parametric piece is present, or when any part of it
    // was authored; a geometry-only document with no
    // scene block at all is package-grade data.
    let (render, camera, lights) = match (&doc.render, &doc.camera_gltf, &doc.lights) {
        (Some(r), Some(c), Some(l)) => (r, c, l),
        (None, None, None) if any_parametric => {
            return Err(doc_err(format!(
                "env-set/2 document {:?} carries parametric pieces but no scene \
                 block — render, camera_gltf and lights are required",
                doc.env_id
            )));
        }
        (None, None, None) => {
            return Err(doc_err(format!(
                "env-set/2 document {:?} is geometry-only and carries no scene \
                 block (render/camera_gltf/lights) — it is package-grade data: \
                 load it with load_env_package / parse_geometry_document \
                 (crate::envpkg), or bake a survey scene block in with \
                 env-set-convert",
                doc.env_id
            )));
        }
        _ => {
            return Err(doc_err(format!(
                "env-set/2 document {:?} carries an incomplete scene block — \
                 render, camera_gltf and lights stand or fall together",
                doc.env_id
            )));
        }
    };
    validate_scene_block(render, lights)?;
    let mut pieces = Vec::with_capacity(kinds.len());
    let mut geometry_pieces = Vec::new();
    for kind in kinds {
        match kind {
            Kind::Parametric(spec) => pieces.push(build_piece(&spec)?),
            Kind::Geometry(spec) => {
                let (data, material, toon) = geometry_data(spec)?;
                let material = match &material {
                    Some(m) => build_material(m, &data.name)?,
                    None => SetMaterial {
                        albedo: SURVEY_DEFAULT_ALBEDO,
                        roughness: SURVEY_DEFAULT_ROUGHNESS,
                        emission: [0.0; 3],
                        emission_strength: 0.0,
                    },
                };
                let toon = match &toon {
                    Some(t) => Some(build_toon(t, &data.name)?),
                    None => None,
                };
                pieces.push(build_geometry_set_piece(&data, material, toon)?);
                geometry_pieces.push(data);
            }
        }
    }
    let (tan_half_x, tan_half_y) = lens_tangents(doc.lens.as_ref())?;
    let scene = assemble_scene(camera, lights, tan_half_x, tan_half_y, pieces)?;
    Ok(EnvScene {
        scene,
        env_id: doc.env_id.clone(),
        render_width: render.width,
        render_height: render.height,
        warm_cool: lights.warm_cool as f32,
        geometry_pieces,
    })
}

/// Parse a geometry document (either legacy string) into
/// its authored piece data — the package route's parse
/// step, with the same strictness as the scene loader:
/// every piece must be a geometry piece, indices and
/// anchors are validated, names must be unique.
pub fn parse_geometry_document(bytes: &[u8]) -> Result<GeometryDocument, RenderError> {
    let value: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|e| doc_err(format!("geometry document does not parse: {e}")))?;
    let format = value
        .get("format")
        .and_then(|f| f.as_str())
        .unwrap_or("")
        .to_string();
    if format == ENV_SET_MANIFEST_FORMAT {
        return Err(doc_err(format!(
            "{ENV_SET_MANIFEST_FORMAT:?} is a package manifest, not a geometry \
             document — load the package directory with load_env_package \
             (crate::envpkg)"
        )));
    }
    if format != ENV_SET_FORMAT && format != ENV_SET_FORMAT_V2 {
        return Err(doc_err(format!(
            "geometry document format {format:?} is not {ENV_SET_FORMAT:?} or \
             {ENV_SET_FORMAT_V2:?}"
        )));
    }
    let env_id = value
        .get("env_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if env_id.is_empty() {
        return Err(doc_err("geometry document has an empty env_id"));
    }
    let raw_pieces = value
        .get("pieces")
        .and_then(|p| p.as_array())
        .ok_or_else(|| doc_err("geometry document carries no pieces array"))?;
    if raw_pieces.is_empty() {
        return Err(doc_err(format!(
            "geometry document {env_id:?} declares no pieces"
        )));
    }
    let mut pieces = Vec::with_capacity(raw_pieces.len());
    for (i, raw) in raw_pieces.iter().enumerate() {
        if raw.get("positions").is_none() {
            let name = raw
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or("<unnamed>");
            return Err(doc_err(format!(
                "geometry document piece #{i} ({name:?}) is not a geometry piece \
                 (no positions) — a geometry document carries measured pieces \
                 only; parametric pieces belong in a scene document"
            )));
        }
        let spec: GeometryPieceSpec = serde_json::from_value(raw.clone())
            .map_err(|e| doc_err(format!("geometry piece #{i} does not parse: {e}")))?;
        let (data, _, _) = geometry_data(spec)?;
        pieces.push(data);
    }
    check_unique_names(pieces.iter().map(|p| p.name.as_str()))?;
    Ok(GeometryDocument {
        env_id,
        format,
        pieces,
    })
}

/// Validate a geometry piece spec into its carried data,
/// returning the authored material/toon specs alongside
/// (the scene route consumes them; the data route drops
/// them by design).
fn geometry_data(
    spec: GeometryPieceSpec,
) -> Result<(GeometryPieceData, Option<MaterialSpec>, Option<ToonSpec>), RenderError> {
    let name = spec.name.clone();
    if name.is_empty() {
        return Err(doc_err("a geometry piece has an empty name"));
    }
    if spec.layer.is_empty() {
        return Err(doc_err(format!(
            "geometry piece {name:?}: layer is empty — the layer names what \
             produced the piece"
        )));
    }
    if !spec.height_offset.is_finite() {
        return Err(doc_err(format!(
            "geometry piece {name:?}: height_offset is not finite"
        )));
    }
    if spec.positions.is_empty() {
        return Err(doc_err(format!(
            "geometry piece {name:?} declares no positions"
        )));
    }
    for (i, p) in spec.positions.iter().enumerate() {
        if !finite3(*p) {
            return Err(doc_err(format!(
                "geometry piece {name:?}: position {i} is not finite"
            )));
        }
    }
    let count = spec.positions.len();
    for (fi, face) in spec.faces.iter().enumerate() {
        if face.len() < 3 {
            return Err(doc_err(format!(
                "geometry piece {name:?}: face {fi} has {} indices; a face loop \
                 needs at least 3",
                face.len()
            )));
        }
        for &v in face {
            if (v as usize) >= count {
                return Err(doc_err(format!(
                    "geometry piece {name:?}: face {fi} cites vertex {v}, but \
                     the piece declares {count} positions"
                )));
            }
        }
    }
    for (ei, edge) in spec.edges.iter().enumerate() {
        for &v in edge {
            if (v as usize) >= count {
                return Err(doc_err(format!(
                    "geometry piece {name:?}: edge {ei} cites vertex {v}, but \
                     the piece declares {count} positions"
                )));
            }
        }
    }
    let mut anchor_names = std::collections::BTreeSet::new();
    for anchor in &spec.anchors {
        if !finite3(anchor.position) {
            return Err(doc_err(format!(
                "geometry piece {name:?}: anchor {:?} position is not finite",
                anchor.name
            )));
        }
        if !anchor_names.insert(anchor.name.clone()) {
            return Err(doc_err(format!(
                "geometry piece {name:?} declares anchor {:?} twice",
                anchor.name
            )));
        }
    }
    Ok((
        GeometryPieceData {
            name,
            layer: spec.layer.clone(),
            height_offset: spec.height_offset,
            positions: spec.positions.clone(),
            faces: spec.faces.clone(),
            edges: spec.edges.clone(),
            anchors: spec
                .anchors
                .iter()
                .map(|a| GeometryAnchor {
                    name: a.name.clone(),
                    position: a.position,
                })
                .collect(),
            tags: spec.tags.clone(),
        },
        spec.material,
        spec.toon,
    ))
}

/// Newell's method over a face loop: the area-weighted
/// plane normal of the polygon the source measured.
fn newell_normal(positions: &[[f64; 3]], face: &[u32]) -> [f64; 3] {
    let mut n = [0.0f64; 3];
    for i in 0..face.len() {
        let a = positions[face[i] as usize];
        let b = positions[face[(i + 1) % face.len()] as usize];
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    n
}

/// Build the renderable piece for measured geometry:
/// fan triangulation, per-face flat normals (Newell —
/// the source carries no normals, and smooth ones would
/// invent curvature measured geometry does not have),
/// the shared axis conversion, identity model matrix
/// (positions are already world-frame). `height_offset`
/// is provenance and is NOT applied here — the emitter
/// already shifted the positions by it. A zero-area face
/// is refused by name: the source measured a loop, and a
/// loop that encloses nothing is a corrupt measurement,
/// not a triangle to invent.
pub fn build_geometry_set_piece(
    data: &GeometryPieceData,
    material: SetMaterial,
    toon: Option<SetToon>,
) -> Result<SetPiece, RenderError> {
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    for (fi, face) in data.faces.iter().enumerate() {
        let n = newell_normal(&data.positions, face);
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len <= 0.0 || !len.is_finite() {
            return Err(doc_err(format!(
                "geometry piece {:?}: face {fi} is degenerate (zero area) — a \
                 measured loop must enclose area",
                data.name
            )));
        }
        let n = [
            (n[0] / len) as f32,
            (n[1] / len) as f32,
            (n[2] / len) as f32,
        ];
        for k in 1..face.len() - 1 {
            for &idx in &[face[0], face[k], face[k + 1]] {
                let p = data.positions[idx as usize];
                positions.push([p[0] as f32, p[1] as f32, p[2] as f32]);
                normals.push(n);
            }
        }
    }
    let (positions, normals) = convert_geometry(&positions, &normals);
    let indices: Vec<u32> = (0..positions.len() as u32).collect();
    Ok(SetPiece {
        // The deliberate-leak discipline of build_piece:
        // names are process-lifetime scene data, bounded
        // by the piece count.
        name: Box::leak(data.name.clone().into_boxed_str()),
        positions,
        normals,
        indices,
        material,
        model: Mat4::from_rows([
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]),
        is_toy: false,
        toon,
        visible_from: 0,
        visible_until: u32::MAX,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = r#"{
        "format": "env-set/1",
        "env_id": "test.room",
        "render": { "width": 320, "height": 240 },
        "camera_gltf": {
            "eye": [0.0, 1.5, 4.0],
            "target": [0.0, 1.0, 0.0],
            "up": [0.0, 1.0, 0.0]
        },
        "lights": {
            "sun_to_light_gltf": [-0.55, 0.62, 0.45],
            "sun_energy": 2.6,
            "fill_to_light_gltf": [0.65, 0.25, 0.35],
            "fill_energy": 0.5,
            "world": [0.075, 0.062, 0.055],
            "warm_cool": 0.3
        },
        "pieces": [
            {
                "name": "Floor",
                "shape": "box",
                "position": [0.0, 0.0, -0.05],
                "scale": [2.6, 2.3, 0.05],
                "material": { "albedo": [0.16, 0.15, 0.14], "roughness": 0.9 },
                "toon": { "material_id": 3, "ao": 0.92, "spec": 0.0, "metal": 0.0 }
            },
            {
                "name": "Stand",
                "shape": "cylinder",
                "position": [1.5, 0.95, 0.5],
                "scale": [0.035, 0.035, 0.5],
                "material": { "albedo": [0.35, 0.33, 0.3], "roughness": 0.4 }
            }
        ]
    }"#;

    fn mutated(old: &str, new: &str) -> Vec<u8> {
        DOC.replacen(old, new, 1).into_bytes()
    }

    // -- validation half ----------------------------------

    #[test]
    fn well_formed_document_builds_a_scene() {
        let env = load_env_scene(DOC.as_bytes()).expect("test document loads");
        assert_eq!(env.env_id, "test.room");
        assert_eq!(env.render_width, 320);
        assert_eq!(env.scene.pieces.len(), 2);
        let floor = &env.scene.pieces[0];
        assert_eq!(floor.name, "Floor");
        let toon = floor.toon.expect("floor carries a binding");
        assert_eq!(toon.material_id, 3);
        assert!((toon.ao - 0.92).abs() < 1e-6);
        assert!(
            env.scene.pieces[1].toon.is_none(),
            "unbound piece stays legacy"
        );
        assert!((env.scene.sun.energy - 2.6).abs() < 1e-6);
        assert!((env.warm_cool - 0.3).abs() < 1e-6);
        // The sun direction is normalised at load.
        let s = env.scene.sun.to_light;
        let len = (s.x * s.x + s.y * s.y + s.z * s.z).sqrt();
        assert!((len - 1.0).abs() < 1e-5, "sun direction unit, got {len}");
    }

    #[test]
    fn twin_loads_are_identical() {
        let a = load_env_scene(DOC.as_bytes()).expect("first load");
        let b = load_env_scene(DOC.as_bytes()).expect("second load");
        assert_eq!(a.scene.pieces.len(), b.scene.pieces.len());
        for (pa, pb) in a.scene.pieces.iter().zip(b.scene.pieces.iter()) {
            assert_eq!(pa.positions, pb.positions);
            assert_eq!(pa.model.m, pb.model.m);
            assert_eq!(
                pa.toon.map(|t| t.material_id),
                pb.toon.map(|t| t.material_id)
            );
        }
    }

    #[test]
    fn registry_table() {
        assert!(registry_allows_set_piece(0));
        assert!(registry_allows_set_piece(3));
        assert!(registry_allows_set_piece(15));
        assert!(!registry_allows_set_piece(1), "face is character-only");
        assert!(!registry_allows_set_piece(2), "hair is character-only");
        assert!(!registry_allows_set_piece(16));
    }

    // -- adversarial half ---------------------------------

    #[test]
    fn character_only_ids_are_refused_by_name() {
        for id in ["1", "2"] {
            let bad = mutated("\"material_id\": 3", &format!("\"material_id\": {id}"));
            let err = load_env_scene(&bad).expect_err("character-only ID must refuse");
            assert!(err.to_string().contains("refused"), "named refusal: {err}");
        }
        let bad = mutated("\"material_id\": 3", "\"material_id\": 16");
        assert!(
            load_env_scene(&bad).is_err(),
            "ID above the registry refuses"
        );
    }

    #[test]
    fn wrong_format_and_unknown_shape_refuse() {
        // Superseded in part by the reconciliation
        // (2026-12-10): "env-set/2" is now a valid format
        // (the mutated document below loads under it — see
        // the reconciliation tests), so the wrong-format
        // probe uses a string no grammar claims.
        let bad = mutated("\"env-set/1\"", "\"env-set/9\"");
        assert!(load_env_scene(&bad).is_err());
        let bad = mutated("\"shape\": \"box\"", "\"shape\": \"prism\"");
        let err = load_env_scene(&bad).expect_err("unknown shape must refuse");
        assert!(err.to_string().contains("unknown shape"), "{err}");
    }

    #[test]
    fn degenerate_values_refuse() {
        // Zero scale.
        let bad = mutated("\"scale\": [2.6, 2.3, 0.05]", "\"scale\": [2.6, 2.3, 0.0]");
        assert!(load_env_scene(&bad).is_err());
        // warm_cool out of range.
        let bad = mutated("\"warm_cool\": 0.3", "\"warm_cool\": 1.5");
        assert!(load_env_scene(&bad).is_err());
        // tube_ratio on a box.
        let bad = mutated(
            "\"material\": { \"albedo\": [0.16, 0.15, 0.14], \"roughness\": 0.9 }",
            "\"tube_ratio\": 0.2, \"material\": { \"albedo\": [0.16, 0.15, 0.14], \"roughness\": 0.9 }",
        );
        assert!(load_env_scene(&bad).is_err());
        // Unknown top-level field (deny_unknown_fields).
        let bad = mutated(
            "\"env_id\": \"test.room\"",
            "\"env_id\": \"test.room\", \"bogus\": 1",
        );
        assert!(load_env_scene(&bad).is_err());
    }

    // -- the reconciliation (env-set/2, 2026-12-10) ------

    /// One geometry piece: a building quad in TM frame
    /// (x east, y north, z up), as blosm writes it.
    const GEO_PIECE: &str = r#"{
        "name": "building/1", "layer": "buildings", "height_offset": 0.0,
        "positions": [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 8.0, 0.0], [0.0, 8.0, 0.0]],
        "faces": [[0, 1, 2, 3]],
        "edges": [[0, 1], [1, 2], [2, 3], [3, 0]],
        "anchors": [{"name": "origin", "position": [0.0, 0.0, 0.0]}],
        "tags": {"osm:way": "42"}
    }"#;

    fn v2_doc(pieces: &str, scene_block: bool) -> Vec<u8> {
        let scene = if scene_block {
            r#""render": { "width": 320, "height": 240 },
               "camera_gltf": { "eye": [30.0, 20.0, 30.0], "target": [5.0, 0.0, -4.0], "up": [0.0, 1.0, 0.0] },
               "lights": { "sun_to_light_gltf": [-0.55, 0.62, 0.45], "sun_energy": 2.6,
                           "fill_to_light_gltf": [0.65, 0.25, 0.35], "fill_energy": 0.5,
                           "world": [0.075, 0.062, 0.055], "warm_cool": 0.3 },"#
        } else {
            ""
        };
        format!(
            r#"{{"format": "env-set/2", "env_id": "reconcile.test", {scene} "pieces": [{pieces}]}}"#
        )
        .into_bytes()
    }

    #[test]
    fn v2_geometry_piece_triangulates_with_flat_normals() {
        let env = load_env_scene(&v2_doc(GEO_PIECE, true)).expect("v2 geometry loads");
        assert_eq!(env.scene.pieces.len(), 1);
        let piece = &env.scene.pieces[0];
        // One quad face -> two fan triangles -> 6 corners.
        assert_eq!(piece.positions.len(), 6);
        assert_eq!(piece.indices.len(), 6);
        // The authored +z normal converts to glTF +y.
        for n in &piece.normals {
            assert!((n[1] - 1.0).abs() < 1e-6, "normal {n:?}");
        }
        // Authored (10, 8, 0) TM -> glTF (10, 0, -8).
        assert!(
            piece.positions.iter().any(|p| (p[0] - 10.0).abs() < 1e-6
                && p[1].abs() < 1e-6
                && (p[2] + 8.0).abs() < 1e-6)
        );
        // Unbound geometry takes the named survey default.
        assert_eq!(piece.material.albedo, SURVEY_DEFAULT_ALBEDO);
        assert!(piece.toon.is_none());
        // The authored data rides the load.
        assert_eq!(env.geometry_pieces.len(), 1);
        assert_eq!(env.geometry_pieces[0].layer, "buildings");
        assert_eq!(env.geometry_pieces[0].tags["osm:way"], "42");
    }

    #[test]
    fn v2_mixed_document_loads_both_kinds() {
        let parametric = r#"{ "name": "Plinth", "shape": "box",
            "position": [0.0, 0.0, 0.3], "scale": [0.9, 0.9, 0.3],
            "material": { "albedo": [0.42, 0.4, 0.38], "roughness": 0.85 } }"#;
        let doc = v2_doc(&format!("{parametric}, {GEO_PIECE}"), true);
        let env = load_env_scene(&doc).expect("mixed v2 loads");
        assert_eq!(env.scene.pieces.len(), 2);
        assert_eq!(env.geometry_pieces.len(), 1);
    }

    #[test]
    fn v1_document_still_loads_under_v2_dispatch() {
        // The probe must not disturb the legacy grammar:
        // the test room (the fold gate's positive control)
        // loads exactly as before.
        let env = load_env_scene(DOC.as_bytes()).expect("legacy document loads");
        assert_eq!(env.scene.pieces.len(), 2);
        assert!(env.geometry_pieces.is_empty());
    }

    #[test]
    fn v2_geometry_only_without_scene_block_refuses_with_remedy() {
        let err = load_env_scene(&v2_doc(GEO_PIECE, false))
            .expect_err("geometry-only without a scene block refuses");
        let msg = err.to_string();
        assert!(msg.contains("package-grade"), "{msg}");
        assert!(msg.contains("env-set-convert"), "{msg}");
    }

    #[test]
    fn v2_piece_with_both_kinds_refuses() {
        let both = GEO_PIECE.replace(
            "\"name\": \"building/1\"",
            "\"name\": \"building/1\", \"shape\": \"box\", \"scale\": [1.0, 1.0, 1.0], \
             \"material\": {\"albedo\": [0.5, 0.5, 0.5], \"roughness\": 0.9}",
        );
        let err = load_env_scene(&v2_doc(&both, true)).expect_err("both kinds refuse");
        assert!(err.to_string().contains("never both"), "{err}");
    }

    #[test]
    fn duplicate_piece_names_refuse() {
        let doc = v2_doc(&format!("{GEO_PIECE}, {GEO_PIECE}"), true);
        let err = load_env_scene(&doc).expect_err("duplicate names refuse");
        assert!(err.to_string().contains("more than once"), "{err}");
    }

    #[test]
    fn legacy_package_document_gets_the_typed_error() {
        // The Fold 9 defect, re-run at the loader: a /1
        // geometry document (blosm's pieces.json shape)
        // must fail by name and remedy, never with the
        // bare unknown-field refusal.
        let pkg =
            format!(r#"{{"format": "env-set/1", "env_id": "pkg.test", "pieces": [{GEO_PIECE}]}}"#);
        let err = load_env_scene(pkg.as_bytes()).expect_err("package fed as document refuses");
        let msg = err.to_string();
        assert!(msg.contains("geometry package"), "{msg}");
        assert!(msg.contains("load_env_package"), "{msg}");
        assert!(!msg.contains("unknown field"), "{msg}");
    }

    #[test]
    fn manifest_document_gets_the_typed_error() {
        let manifest = r#"{"format": "env-set-manifest/1", "env_id": "pkg.test",
            "files": {"pieces.json": "00"}, "pieces": ["building/1"]}"#;
        let err =
            load_env_scene(manifest.as_bytes()).expect_err("manifest fed as document refuses");
        assert!(err.to_string().contains("package manifest"), "{err}");
    }

    #[test]
    fn height_offset_is_never_reapplied() {
        // Terrain semantics: positions already carry the
        // shift; a vertex stored at z = 12.5 with
        // height_offset 2.5 must build at glTF y = 12.5,
        // not 15.0.
        let piece = GEO_PIECE
            .replace("\"height_offset\": 0.0", "\"height_offset\": 2.5")
            .replace("[0.0, 8.0, 0.0]", "[0.0, 8.0, 12.5]");
        let env = load_env_scene(&v2_doc(&piece, true)).expect("loads");
        let built = &env.scene.pieces[0];
        assert!(built.positions.iter().any(|p| (p[1] - 12.5).abs() < 1e-5));
        assert!(built.positions.iter().all(|p| (p[1] - 15.0).abs() > 1e-5));
    }

    #[test]
    fn degenerate_face_refuses_by_name() {
        let piece = GEO_PIECE.replace(
            "[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 8.0, 0.0], [0.0, 8.0, 0.0]]",
            "[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [20.0, 0.0, 0.0], [30.0, 0.0, 0.0]]",
        );
        let err = load_env_scene(&v2_doc(&piece, true)).expect_err("collinear face refuses");
        assert!(err.to_string().contains("degenerate"), "{err}");
    }

    #[test]
    fn geometry_document_parses_both_legacy_strings() {
        for format in ["env-set/1", "env-set/2"] {
            let text = format!(
                r#"{{"format": "{format}", "env_id": "pkg.test", "pieces": [{GEO_PIECE}]}}"#
            );
            let parsed =
                parse_geometry_document(text.as_bytes()).expect("geometry document parses");
            assert_eq!(parsed.env_id, "pkg.test");
            assert_eq!(parsed.pieces.len(), 1);
            assert_eq!(parsed.pieces[0].anchors[0].name, "origin");
        }
    }
}
