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

use serde::Deserialize;

use crate::error::RenderError;
use crate::math::{Mat4, V3};
use crate::setscene::{
    ArcScene, DirectionalLight, SetMaterial, SetPiece, SetToon, convert_geometry, cube_indices,
    cube_normals, cube_positions, cylinder, piece_matrix, torus, uv_sphere,
};

/// The document format this loader accepts.
pub const ENV_SET_FORMAT: &str = "env-set/1";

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
const PLATE_TAN_HALF_X: f64 = 0.4 / 1.444_444_417_953_491_2;
const PLATE_TAN_HALF_Y: f64 = 0.5 / 1.444_444_417_953_491_2;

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
    let m = &spec.material;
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
    let toon = match &spec.toon {
        Some(t) => {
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
            Some(SetToon {
                material_id: t.material_id,
                ao: t.ao,
                spec: t.spec,
                metal: t.metal,
            })
        }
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
        material: SetMaterial {
            albedo: m.albedo,
            roughness: m.roughness,
            emission: m.emission.unwrap_or([0.0; 3]),
            emission_strength,
        },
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

/// Load and validate an `env-set/1` document, building the
/// engine scene. Fail-closed: any violation is a typed
/// error naming the piece or field, never a default.
pub fn load_env_scene(bytes: &[u8]) -> Result<EnvScene, RenderError> {
    let doc: EnvDoc = serde_json::from_slice(bytes)
        .map_err(|e| doc_err(format!("document does not parse: {e}")))?;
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
    if doc.render.width == 0
        || doc.render.width > 4096
        || doc.render.height == 0
        || doc.render.height > 4096
    {
        return Err(doc_err("render size outside 1..=4096"));
    }
    let lights = &doc.lights;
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
    let mut pieces = Vec::with_capacity(doc.pieces.len());
    for spec in &doc.pieces {
        pieces.push(build_piece(spec)?);
    }
    let (tan_half_x, tan_half_y) = match &doc.lens {
        Some(l) => {
            if !finite3([l.tan_half_x, l.tan_half_y, 0.0])
                || l.tan_half_x <= 0.0
                || l.tan_half_y <= 0.0
            {
                return Err(doc_err("lens tangents must be positive and finite"));
            }
            (l.tan_half_x, l.tan_half_y)
        }
        None => (PLATE_TAN_HALF_X, PLATE_TAN_HALF_Y),
    };
    let scene = ArcScene {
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
        view: view_matrix(
            doc.camera_gltf.eye,
            doc.camera_gltf.target,
            doc.camera_gltf.up,
        ),
        tan_half_x,
        tan_half_y,
        near: 0.1,
        far: 1000.0,
        pieces,
        local_lights: Vec::new(),
    };
    Ok(EnvScene {
        scene,
        env_id: doc.env_id.clone(),
        render_width: doc.render.width,
        render_height: doc.render.height,
        warm_cool: lights.warm_cool as f32,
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
        let bad = mutated("\"env-set/1\"", "\"env-set/2\"");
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
}
