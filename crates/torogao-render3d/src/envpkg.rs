//! The env-set package route (reconciliation, 2026-12-10):
//! loads a blosm-style env-set **package directory** —
//! `manifest.json` (`env-set-manifest/1`) citing
//! `pieces.json` by SHA-256 — verifies it fail-closed,
//! and builds renderable scenes from the measured
//! geometry under a **declared survey rig**.
//!
//! Why a survey rig exists: a geometry package is
//! measured data — its producer (an OSM import, a terrain
//! build) has no camera and no lights to author, and the
//! format discipline forbids inventing them silently.
//! The survey rig is the declared exception, named here
//! and in the reconciliation record: fixed render size,
//! fixed neutral daylight, and a camera *derived
//! deterministically from the geometry bounds* (centre +
//! a fixed south-east-above offset scaled by the bounding
//! radius), so the same package always surveys to the
//! same frame. [`survey_document`] bakes exactly that rig
//! into an ordinary `env-set/2` document — after
//! conversion the rig is data, editable like any other
//! document, and the survey disappears into authorship.
//!
//! Verification discipline: the manifest's format string
//! must be `env-set-manifest/1`, the `pieces.json` bytes
//! must hash to the manifest's cited SHA-256, the
//! manifest's `env_id` must equal the document's, and
//! the manifest's piece-name list must equal the
//! document's piece names in order. Every failure is a
//! typed refusal naming what diverged — a package that
//! does not verify does not load.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::envset::{
    ENV_SET_FORMAT_V2, ENV_SET_MANIFEST_FORMAT, EnvScene, GeometryPieceData, PLATE_TAN_HALF_X,
    PLATE_TAN_HALF_Y, SURVEY_DEFAULT_ALBEDO, SURVEY_DEFAULT_ROUGHNESS, build_geometry_set_piece,
    parse_geometry_document, view_matrix,
};
use crate::error::RenderError;
use crate::math::V3;
use crate::setscene::{ArcScene, DirectionalLight, SetMaterial, blender_to_gltf};

/// The survey rig's declared constants. Changing any of
/// them changes every survey frame — that is the point of
/// declaring them in one place.
pub const SURVEY_WIDTH: u32 = 1024;
pub const SURVEY_HEIGHT: u32 = 800;
pub const SURVEY_SUN_TO_LIGHT: [f64; 3] = [-0.55, 0.62, 0.45];
pub const SURVEY_SUN_ENERGY: f64 = 1.6;
pub const SURVEY_FILL_TO_LIGHT: [f64; 3] = [0.65, 0.25, 0.35];
pub const SURVEY_FILL_ENERGY: f64 = 0.5;
pub const SURVEY_WORLD: [f64; 3] = [0.10, 0.10, 0.105];
pub const SURVEY_WARM_COOL: f64 = 0.5;
/// The camera offset from the bounds centre, in units of
/// the bounding radius: east, up, south (glTF frame) — a
/// surveyor's three-quarter view.
pub const SURVEY_EYE_OFFSET: [f64; 3] = [1.3, 1.1, 1.7];

/// A verified env-set package: the geometry data plus the
/// hashes that verified it.
#[derive(Debug)]
pub struct EnvPackage {
    pub env_id: String,
    /// SHA-256 of the `manifest.json` bytes as read — the
    /// citation level-record composes by.
    pub manifest_sha256: String,
    /// SHA-256 of the `pieces.json` bytes, as verified
    /// against the manifest.
    pub pieces_sha256: String,
    pub pieces: Vec<GeometryPieceData>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: String,
    env_id: String,
    files: BTreeMap<String, String>,
    pieces: Vec<String>,
}

fn doc(detail: String) -> RenderError {
    RenderError::Document(detail)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Load and verify a package directory. See the module
/// docs for the verification discipline.
pub fn load_env_package(dir: &Path) -> Result<EnvPackage, RenderError> {
    let manifest_bytes = std::fs::read(dir.join("manifest.json")).map_err(|e| {
        doc(format!(
            "env-set package {}: cannot read manifest.json: {e}",
            dir.display()
        ))
    })?;
    let manifest: Manifest = serde_json::from_slice(&manifest_bytes).map_err(|e| {
        doc(format!(
            "env-set package {}: manifest.json does not parse: {e}",
            dir.display()
        ))
    })?;
    if manifest.format != ENV_SET_MANIFEST_FORMAT {
        return Err(doc(format!(
            "env-set package {}: manifest format {:?} is not {ENV_SET_MANIFEST_FORMAT:?}",
            dir.display(),
            manifest.format
        )));
    }
    let cited = manifest.files.get("pieces.json").ok_or_else(|| {
        doc(format!(
            "env-set package {}: manifest cites no pieces.json hash",
            dir.display()
        ))
    })?;
    let pieces_bytes = std::fs::read(dir.join("pieces.json")).map_err(|e| {
        doc(format!(
            "env-set package {}: cannot read pieces.json: {e}",
            dir.display()
        ))
    })?;
    let pieces_sha256 = sha256_hex(&pieces_bytes);
    if pieces_sha256 != *cited {
        return Err(doc(format!(
            "env-set package {}: pieces.json sha256 {pieces_sha256} does not match \
             the manifest's cited {cited} — the package does not verify",
            dir.display()
        )));
    }
    let parsed = parse_geometry_document(&pieces_bytes)?;
    if parsed.env_id != manifest.env_id {
        return Err(doc(format!(
            "env-set package {}: manifest env_id {:?} does not match the \
             document's {:?}",
            dir.display(),
            manifest.env_id,
            parsed.env_id
        )));
    }
    let names: Vec<&str> = parsed.pieces.iter().map(|p| p.name.as_str()).collect();
    let cited_names: Vec<&str> = manifest.pieces.iter().map(|n| n.as_str()).collect();
    if names != cited_names {
        return Err(doc(format!(
            "env-set package {}: manifest piece list {cited_names:?} does not \
             match the document's pieces {names:?}",
            dir.display()
        )));
    }
    Ok(EnvPackage {
        env_id: manifest.env_id.clone(),
        manifest_sha256: sha256_hex(&manifest_bytes),
        pieces_sha256,
        pieces: parsed.pieces,
    })
}

/// The survey material for a dispatch layer — the one
/// place `layer` touches shading. Plaster for buildings
/// (the chamber lock table's value), water and asphalt
/// and grassland for theirs, the named survey default for
/// anything the table does not know.
pub fn survey_material(layer: &str) -> SetMaterial {
    let (albedo, roughness) = match layer {
        "buildings" | "building_parts" => ([0.52, 0.46, 0.38], 0.9),
        "water" => ([0.10, 0.22, 0.38], 0.35),
        "terrain" => ([0.30, 0.36, 0.20], 1.0),
        _ if layer.starts_with("road") => ([0.16, 0.16, 0.17], 0.95),
        _ => (SURVEY_DEFAULT_ALBEDO, SURVEY_DEFAULT_ROUGHNESS),
    };
    SetMaterial {
        albedo,
        roughness,
        emission: [0.0; 3],
        emission_strength: 0.0,
    }
}

/// The survey camera over a package's bounds, in glTF
/// space: eye, target, up, and the eye distance (for the
/// near/far derivation). Deterministic — a pure function
/// of the geometry.
fn survey_camera(pieces: &[GeometryPieceData]) -> Result<([f64; 3], [f64; 3], f64), RenderError> {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for piece in pieces {
        for p in &piece.positions {
            for i in 0..3 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
    }
    if !min.iter().all(|v| v.is_finite()) {
        return Err(doc(
            "env-set survey: the package declares no positions".into()
        ));
    }
    let centre = [
        (min[0] + max[0]) * 0.5,
        (min[1] + max[1]) * 0.5,
        (min[2] + max[2]) * 0.5,
    ];
    let radius =
        ((max[0] - min[0]).powi(2) + (max[1] - min[1]).powi(2) + (max[2] - min[2]).powi(2)).sqrt()
            * 0.5;
    let radius = radius.max(1.0);
    let centre_g = blender_to_gltf(V3::new(centre[0], centre[1], centre[2]));
    let target = [centre_g.x, centre_g.y, centre_g.z];
    let eye = [
        target[0] + SURVEY_EYE_OFFSET[0] * radius,
        target[1] + SURVEY_EYE_OFFSET[1] * radius,
        target[2] + SURVEY_EYE_OFFSET[2] * radius,
    ];
    let dist = ((eye[0] - target[0]).powi(2)
        + (eye[1] - target[1]).powi(2)
        + (eye[2] - target[2]).powi(2))
    .sqrt();
    Ok((eye, target, dist))
}

/// Build the renderable scene for a package under the
/// survey rig: per-layer survey materials, legacy
/// shading path (no toon binding — measured geometry
/// has no registry authorship), the authored data
/// carried on the scene.
pub fn survey_scene(pkg: &EnvPackage) -> Result<EnvScene, RenderError> {
    let (eye, target, dist) = survey_camera(&pkg.pieces)?;
    let mut pieces = Vec::with_capacity(pkg.pieces.len());
    for data in &pkg.pieces {
        pieces.push(build_geometry_set_piece(
            data,
            survey_material(&data.layer),
            None,
        )?);
    }
    Ok(EnvScene {
        scene: ArcScene {
            world: [
                SURVEY_WORLD[0] as f32,
                SURVEY_WORLD[1] as f32,
                SURVEY_WORLD[2] as f32,
            ],
            sun: DirectionalLight {
                to_light: V3::new(
                    SURVEY_SUN_TO_LIGHT[0],
                    SURVEY_SUN_TO_LIGHT[1],
                    SURVEY_SUN_TO_LIGHT[2],
                )
                .normalized(),
                energy: SURVEY_SUN_ENERGY as f32,
            },
            fill: DirectionalLight {
                to_light: V3::new(
                    SURVEY_FILL_TO_LIGHT[0],
                    SURVEY_FILL_TO_LIGHT[1],
                    SURVEY_FILL_TO_LIGHT[2],
                )
                .normalized(),
                energy: SURVEY_FILL_ENERGY as f32,
            },
            view: view_matrix(eye, target, [0.0, 1.0, 0.0]),
            tan_half_x: PLATE_TAN_HALF_X,
            tan_half_y: PLATE_TAN_HALF_Y,
            near: (dist / 100.0).max(0.1),
            far: dist * 4.0 + 500.0,
            pieces,
            local_lights: Vec::new(),
        },
        env_id: pkg.env_id.clone(),
        render_width: SURVEY_WIDTH,
        render_height: SURVEY_HEIGHT,
        warm_cool: SURVEY_WARM_COOL as f32,
        geometry_pieces: pkg.pieces.clone(),
    })
}

#[derive(Serialize)]
struct SurveyDoc {
    format: &'static str,
    env_id: String,
    render: RenderOut,
    camera_gltf: CameraOut,
    lights: LightsOut,
    pieces: Vec<GeometryPieceData>,
}

#[derive(Serialize)]
struct RenderOut {
    width: u32,
    height: u32,
}

#[derive(Serialize)]
struct CameraOut {
    eye: [f64; 3],
    target: [f64; 3],
    up: [f64; 3],
}

#[derive(Serialize)]
struct LightsOut {
    sun_to_light_gltf: [f64; 3],
    sun_energy: f64,
    fill_to_light_gltf: [f64; 3],
    fill_energy: f64,
    world: [f64; 3],
    warm_cool: f64,
}

/// Bake a package into an `env-set/2` scene document
/// with the survey rig as ordinary data — the adapter's
/// product. Deterministic: the same package yields
/// byte-identical output (witnessed by the twin-run
/// test in the crate's proving suite).
pub fn survey_document(pkg: &EnvPackage) -> Result<String, RenderError> {
    let (eye, target, _) = survey_camera(&pkg.pieces)?;
    let out = SurveyDoc {
        format: ENV_SET_FORMAT_V2,
        env_id: pkg.env_id.clone(),
        render: RenderOut {
            width: SURVEY_WIDTH,
            height: SURVEY_HEIGHT,
        },
        camera_gltf: CameraOut {
            eye,
            target,
            up: [0.0, 1.0, 0.0],
        },
        lights: LightsOut {
            sun_to_light_gltf: SURVEY_SUN_TO_LIGHT,
            sun_energy: SURVEY_SUN_ENERGY,
            fill_to_light_gltf: SURVEY_FILL_TO_LIGHT,
            fill_energy: SURVEY_FILL_ENERGY,
            world: SURVEY_WORLD,
            warm_cool: SURVEY_WARM_COOL,
        },
        pieces: pkg.pieces.clone(),
    };
    serde_json::to_string_pretty(&out)
        .map_err(|e| doc(format!("env-set survey document does not serialize: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envset::GeometryAnchor;

    fn quad_package() -> EnvPackage {
        EnvPackage {
            env_id: "survey.test".into(),
            manifest_sha256: "00".into(),
            pieces_sha256: "11".into(),
            pieces: vec![GeometryPieceData {
                name: "building/1".into(),
                layer: "buildings".into(),
                height_offset: 0.0,
                positions: vec![
                    [0.0, 0.0, 0.0],
                    [10.0, 0.0, 0.0],
                    [10.0, 8.0, 0.0],
                    [0.0, 8.0, 0.0],
                ],
                faces: vec![vec![0, 1, 2, 3]],
                edges: vec![[0, 1], [1, 2], [2, 3], [3, 0]],
                anchors: vec![GeometryAnchor {
                    name: "origin".into(),
                    position: [0.0, 0.0, 0.0],
                }],
                tags: BTreeMap::new(),
            }],
        }
    }

    #[test]
    fn survey_camera_frames_the_bounds_centre() {
        let pkg = quad_package();
        let scene = survey_scene(&pkg).expect("survey builds");
        assert_eq!(scene.scene.pieces.len(), 1);
        // Authored centre (5, 4, 0) TM -> glTF (5, 0, -4);
        // in camera space it must sit in front of the
        // camera, inside the frustum tangents.
        let cam = scene.scene.view.transform_point(V3::new(5.0, 0.0, -4.0));
        assert!(cam.z < 0.0, "centre in front: {cam:?}");
        assert!(cam.x.abs() <= -cam.z * scene.scene.tan_half_x + 1e-9);
        assert!(cam.y.abs() <= -cam.z * scene.scene.tan_half_y + 1e-9);
        // Buildings survey as plaster.
        assert_eq!(scene.scene.pieces[0].material.albedo, [0.52, 0.46, 0.38]);
    }

    #[test]
    fn survey_document_is_deterministic_and_loads() {
        let pkg = quad_package();
        let a = survey_document(&pkg).expect("bakes");
        let b = survey_document(&pkg).expect("bakes again");
        assert_eq!(a, b, "twin bake must be byte-identical");
        let env = crate::envset::load_env_scene(a.as_bytes()).expect("baked document loads");
        assert_eq!(env.scene.pieces.len(), 1);
        assert_eq!(env.geometry_pieces.len(), 1);
    }
}
