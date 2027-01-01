//! The pose-stills framing and morph resolution: the
//! stills half of the rig engine's pose test
//! (tools/rig-engine/pose_render.py), in native form.
//!
//! The oracle opens a gated blend, applies a morph set,
//! and renders two stills in the face_stills bench pattern
//! (tools/rig-engine/README.md: face_stills.py is the
//! MoonDeep instrument the pattern comes from): a face
//! close-up at the spec's eye line and a front full-body
//! framed on the evaluated Body bounds. This module holds
//! the pure half of that route — the framing arithmetic
//! and the morph-set resolution — so the numbers are
//! testable without a GPU; the `pose-stills` bin drives
//! the Vulkan backend with them.
//!
//! Framing facts, transcribed from pose_render.py:
//! - eye height = spec.face.eye_z * spec.z_scale
//!   (z_scale defaults to 1.0), in Blender's Z-up space.
//! - face shot: 900x1080, lens 60 mm, camera at
//!   (0, -0.55, eye_z + 0.05) looking at
//!   (0, -0.02, eye_z - 0.03).
//! - front shot: 768x1152, lens 50 mm, camera at
//!   (0, -2.4, top/2 + 0.1) looking at (0, 0, top/2),
//!   where top is the evaluated Body mesh's maximum
//!   height with the morph set applied.
//! - lights: sun (euler 55/0/-25 deg, energy 3.0) and
//!   fill (euler 70/0/140 deg, energy 1.2), world
//!   background (0.16, 0.15, 0.19) — the plate rig's
//!   scene carries the same sun and world; its fill
//!   energy is 1.1, so the bin overrides it to 1.2.
//!
//! Lens -> frustum: Blender's factory camera is a 36 mm
//! sensor with sensor_fit AUTO. Probed on the official
//! Blender 5.3.0 build with pose_render's exact setups
//! (2026-12-29, fov probe): for a portrait canvas AUTO
//! fits the sensor width to the VERTICAL, so
//! tan_half_y = 18/lens and tan_half_x follows the
//! canvas aspect; face (60 mm, 900x1080) measured
//! tan (0.25, 0.30), front (50 mm, 768x1152) measured
//! (0.24, 0.36), clip 0.1..1000. The unit tests pin
//! those measured numbers.

use serde::Serialize;

use crate::math::Mat4;
use crate::math::V3;
use crate::model::Model;
use crate::morph::PackedMorphs;
use crate::reference::skin_mesh;
use crate::setscene::blender_to_gltf;

/// Face shot canvas (pose_render.py, face_stills pattern).
pub const FACE_WIDTH: u32 = 900;
/// Face shot canvas height.
pub const FACE_HEIGHT: u32 = 1080;
/// Face shot lens, mm.
pub const FACE_LENS_MM: f64 = 60.0;
/// Front shot canvas.
pub const FRONT_WIDTH: u32 = 768;
/// Front shot canvas height.
pub const FRONT_HEIGHT: u32 = 1152;
/// Front shot lens, mm.
pub const FRONT_LENS_MM: f64 = 50.0;

/// One shot's framing, in glTF space (the renderer's
/// space): canvas, camera eye/target, and the projection
/// tangents Blender resolves from the lens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shot {
    pub width: u32,
    pub height: u32,
    /// Camera position, glTF space.
    pub eye: [f64; 3],
    /// Look-at target, glTF space.
    pub target: [f64; 3],
    pub tan_half_x: f64,
    pub tan_half_y: f64,
}

/// Blender AUTO sensor fit for a factory camera (36 mm
/// sensor): the fit dimension takes tan = 18/lens, the
/// other follows the canvas aspect. Landscape fits the
/// width horizontally; portrait fits the sensor width
/// to the vertical (the probed behaviour above).
pub fn lens_tan_half(lens_mm: f64, width: u32, height: u32) -> (f64, f64) {
    let fit = 18.0 / lens_mm;
    if width >= height {
        (fit, fit * f64::from(height) / f64::from(width))
    } else {
        (fit * f64::from(width) / f64::from(height), fit)
    }
}

fn gltf(blender: [f64; 3]) -> [f64; 3] {
    let v = blender_to_gltf(V3::new(blender[0], blender[1], blender[2]));
    [v.x, v.y, v.z]
}

/// The eye height pose_render.py computes from a spec
/// document: face.eye_z * z_scale (default 1.0). A spec
/// without a numeric face.eye_z is a named refusal.
pub fn eye_height(spec: &serde_json::Value) -> Result<f64, String> {
    let eye_z = spec
        .get("face")
        .and_then(|f| f.get("eye_z"))
        .and_then(serde_json::Value::as_f64)
        .ok_or("spec carries no numeric face.eye_z")?;
    let z_scale = spec
        .get("z_scale")
        .and_then(serde_json::Value::as_f64)
        .unwrap_or(1.0);
    Ok(eye_z * z_scale)
}

/// The face close-up framing for an eye height (metres,
/// Blender Z-up value; converted to glTF space here).
pub fn face_shot(eye_z: f64) -> Shot {
    let (tan_half_x, tan_half_y) = lens_tan_half(FACE_LENS_MM, FACE_WIDTH, FACE_HEIGHT);
    Shot {
        width: FACE_WIDTH,
        height: FACE_HEIGHT,
        eye: gltf([0.0, -0.55, eye_z + 0.05]),
        target: gltf([0.0, -0.02, eye_z - 0.03]),
        tan_half_x,
        tan_half_y,
    }
}

/// The front full-body framing for an evaluated Body
/// top height (metres; Blender Z == glTF Y under the
/// axis map, so the value carries over unchanged).
pub fn front_shot(top: f64) -> Shot {
    let (tan_half_x, tan_half_y) = lens_tan_half(FRONT_LENS_MM, FRONT_WIDTH, FRONT_HEIGHT);
    let mid = top / 2.0;
    Shot {
        width: FRONT_WIDTH,
        height: FRONT_HEIGHT,
        eye: gltf([0.0, -2.4, mid + 0.1]),
        target: gltf([0.0, 0.0, mid]),
        tan_half_x,
        tan_half_y,
    }
}

/// World -> camera view matrix for an eye/target camera
/// (glTF space, camera looks along its -Z, world up +Y):
/// the same construction the crate's still bins use.
pub fn view_matrix(eye: [f64; 3], target: [f64; 3]) -> Mat4 {
    fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
        [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
    }
    fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    }
    fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }
    fn normalized(a: [f64; 3]) -> [f64; 3] {
        let len = dot(a, a).sqrt();
        [a[0] / len, a[1] / len, a[2] / len]
    }
    let up = [0.0, 1.0, 0.0];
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

/// One requested morph from morphs.json.
#[derive(Debug, Clone, PartialEq)]
pub struct MorphRequest {
    pub name: String,
    pub weight: f64,
}

/// Parse morphs.json: an array of {"name", "weight"}
/// objects, pose_render.py's contract. Anything else
/// is a named refusal, never a panic.
pub fn parse_morphs(text: &str) -> Result<Vec<MorphRequest>, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("morphs file does not parse: {e}"))?;
    let list = value.as_array().ok_or("morphs file is not an array")?;
    let mut out = Vec::with_capacity(list.len());
    for (i, entry) in list.iter().enumerate() {
        let name = entry
            .get("name")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| format!("morphs[{i}] carries no string name"))?;
        let weight = entry
            .get("weight")
            .and_then(serde_json::Value::as_f64)
            .ok_or_else(|| format!("morphs[{i}] ({name}) carries no numeric weight"))?;
        out.push(MorphRequest {
            name: name.to_string(),
            weight,
        });
    }
    Ok(out)
}

/// One measured morph row, pose_render.py's result.json
/// shape (the `missing` key appears only when true,
/// exactly as the script and pose-measure write it).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MeasuredRow {
    pub name: String,
    pub weight: f64,
    pub max_displacement_m: f64,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub missing: bool,
}

/// A resolved morph set: per-mesh weights for the draw,
/// the measurement rows for result.json, and the names
/// the artefact does not carry.
#[derive(Debug, Clone)]
pub struct ResolvedMorphs {
    /// Morph weights per mesh, in model mesh order.
    pub mesh_weights: Vec<Vec<f32>>,
    pub measured: Vec<MeasuredRow>,
    pub missing: Vec<String>,
}

/// Resolve a morph set against a model, with the
/// oracle's semantics: the script drives the _Body
/// object's shape keys only — every Body key starts
/// at 0, then the requested weights are set; a name the
/// Body does not carry is measured 0.0 with missing: true
/// and changes nothing. Other meshes keep the weights
/// the GLB saved (their blend-side values at export).
pub fn resolve_morphs(model: &Model, reqs: &[MorphRequest]) -> Result<ResolvedMorphs, String> {
    let body_index = model
        .meshes
        .iter()
        .position(|m| m.name.ends_with("_Body"))
        .ok_or("artefact carries no _Body mesh")?;
    let body = &model.meshes[body_index];
    let mut mesh_weights: Vec<Vec<f32>> = model
        .meshes
        .iter()
        .map(|m| m.default_weights.clone())
        .collect();
    mesh_weights[body_index] = vec![0.0; body.targets.len()];
    let mut measured = Vec::with_capacity(reqs.len());
    let mut missing = Vec::new();
    for req in reqs {
        match body.target_index(&req.name) {
            Some(ti) => {
                mesh_weights[body_index][ti] = req.weight as f32;
                let maxd = body.targets[ti]
                    .entries
                    .iter()
                    .map(|(_, dpos, _)| {
                        f64::from(dpos[0])
                            .hypot(f64::from(dpos[1]))
                            .hypot(f64::from(dpos[2]))
                    })
                    .fold(0.0_f64, f64::max);
                measured.push(MeasuredRow {
                    name: req.name.clone(),
                    weight: req.weight,
                    max_displacement_m: maxd * req.weight.abs(),
                    missing: false,
                });
            }
            None => {
                missing.push(req.name.clone());
                measured.push(MeasuredRow {
                    name: req.name.clone(),
                    weight: req.weight,
                    max_displacement_m: 0.0,
                    missing: true,
                });
            }
        }
    }
    Ok(ResolvedMorphs {
        mesh_weights,
        measured,
        missing,
    })
}

/// The evaluated Body top height for the front shot:
/// morph-applied, skinned at rest (identity joint
/// matrices — world * inverse-bind at the bind pose),
/// maximum Y. Mirrors the oracle's evaluated-mesh
/// bound; Blender Z and glTF Y are the same axis under
/// the axis map.
pub fn body_top(model: &Model, mesh_weights: &[Vec<f32>]) -> Result<f64, String> {
    let body_index = model
        .meshes
        .iter()
        .position(|m| m.name.ends_with("_Body"))
        .ok_or("artefact carries no _Body mesh")?;
    let packed = PackedMorphs::pack(&model.meshes[body_index]);
    let joints = vec![Mat4::IDENTITY; model.skin.joints.len()];
    let (positions, _) = skin_mesh(
        model,
        body_index,
        &packed,
        &joints,
        &mesh_weights[body_index],
    );
    positions
        .iter()
        .map(|p| f64::from(p[1]))
        .fold(None, |acc: Option<f64>, y| {
            Some(acc.map_or(y, |a| a.max(y)))
        })
        .ok_or_else(|| "artefact _Body mesh has no vertices".to_string())
}

/// Per-mesh visibility for the stills: the oracle hides
/// every mesh whose name contains `OutfitEnd` and shows
/// everything else. The hidden names are the caller's
/// to print — the exclusion is inspectable, never silent.
pub fn visible_meshes(model: &Model) -> Vec<bool> {
    model
        .meshes
        .iter()
        .map(|m| !m.name.contains("OutfitEnd"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Mesh, MorphTarget, Skin};

    fn mesh(name: &str) -> Mesh {
        Mesh {
            name: name.to_string(),
            node: 0,
            material: 0,
            positions: vec![[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 2.0, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            color0: Vec::new(),
            color1: Vec::new(),
            has_color1: false,
            texcoord0: Vec::new(),
            texcoord1: Vec::new(),
            has_texcoord1: false,
            texcoord2: Vec::new(),
            has_texcoord2: false,
            toon_normal: Vec::new(),
            has_toon_normal: false,
            outline_normal: Vec::new(),
            control: Vec::new(),
            has_control: false,
            joints: vec![[0, 0, 0, 0]; 3],
            weights: vec![[1.0, 0.0, 0.0, 0.0]; 3],
            indices: vec![0, 1, 2],
            targets: Vec::new(),
            target_names: Vec::new(),
            default_weights: Vec::new(),
        }
    }

    fn model_with_smile() -> Model {
        let mut body = mesh("Test_Body");
        // Smile delta: vertex 2 moves +0.03 in Y (a 3-4-5
        // scaled delta: (0, 0.03, 0.04) has length 0.05).
        body.targets = vec![MorphTarget {
            entries: vec![(2, [0.0, 0.03, 0.04], [0.0, 0.0, 0.0])],
            stored_position_entries: 1,
        }];
        body.target_names = vec!["Fac_Mth_Smile".to_string()];
        body.default_weights = vec![0.0];
        Model {
            meshes: vec![body, mesh("Test_Hair")],
            nodes: Vec::new(),
            skin: Skin {
                name: String::new(),
                joints: vec![0],
                inverse_bind: vec![Mat4::IDENTITY],
            },
            materials: Vec::new(),
            albedos: Vec::new(),
        }
    }

    #[test]
    fn lens_tan_half_matches_blender_probe() {
        // Measured on Blender 5.3.0 (see module docs).
        let (tx, ty) = lens_tan_half(60.0, 900, 1080);
        assert!((tx - 0.25).abs() < 1e-12, "face tan_x {tx}");
        assert!((ty - 0.30).abs() < 1e-12, "face tan_y {ty}");
        let (tx, ty) = lens_tan_half(50.0, 768, 1152);
        assert!((tx - 0.24).abs() < 1e-12, "front tan_x {tx}");
        assert!((ty - 0.36).abs() < 1e-12, "front tan_y {ty}");
    }

    #[test]
    fn face_framing_on_known_spec_values() {
        // Solenne fixture spec: eye_z 1.578, z_scale
        // 1.011904761904762 -> eye height 1.596785714...
        let spec = serde_json::json!({
            "face": {"eye_z": 1.578},
            "z_scale": 1.011904761904762
        });
        let eye_z = eye_height(&spec).expect("eye height");
        assert!((eye_z - 1.596_785_714_285_714_3).abs() < 1e-12);
        let shot = face_shot(eye_z);
        assert_eq!((shot.width, shot.height), (900, 1080));
        // glTF: (x, z, -y) of Blender (0, -0.55, eye+0.05).
        assert!((shot.eye[0]).abs() < 1e-12);
        assert!((shot.eye[1] - (eye_z + 0.05)).abs() < 1e-12);
        assert!((shot.eye[2] - 0.55).abs() < 1e-12);
        assert!((shot.target[1] - (eye_z - 0.03)).abs() < 1e-12);
        assert!((shot.target[2] - 0.02).abs() < 1e-12);
    }

    #[test]
    fn front_framing_on_known_top() {
        let shot = front_shot(1.7);
        assert_eq!((shot.width, shot.height), (768, 1152));
        assert!((shot.eye[1] - 0.95).abs() < 1e-12);
        assert!((shot.eye[2] - 2.4).abs() < 1e-12);
        assert!((shot.target[1] - 0.85).abs() < 1e-12);
        assert!((shot.target[2]).abs() < 1e-12);
    }

    #[test]
    fn eye_height_defaults_and_refusals() {
        let spec = serde_json::json!({"face": {"eye_z": 1.5}});
        assert_eq!(eye_height(&spec).expect("eye height"), 1.5);
        assert!(eye_height(&serde_json::json!({"face": {}})).is_err());
        assert!(eye_height(&serde_json::json!({})).is_err());
    }

    #[test]
    fn morph_moves_vertices_by_authored_delta() {
        let model = model_with_smile();
        let reqs = vec![MorphRequest {
            name: "Fac_Mth_Smile".to_string(),
            weight: 1.0,
        }];
        let resolved = resolve_morphs(&model, &reqs).expect("resolve");
        assert_eq!(resolved.mesh_weights[0], vec![1.0]);
        assert!(resolved.missing.is_empty());
        // f32 storage: |(0, 0.03, 0.04)| in f32 is
        // 0.04999999888..., 1.1e-9 off the f64 ideal —
        // the 1e-6 tolerance matches the top asserts.
        assert!((resolved.measured[0].max_displacement_m - 0.05).abs() < 1e-6);
        // Vertex 2 rises 2.0 + 0.03 = 2.03 at weight 1.
        let top = body_top(&model, &resolved.mesh_weights).expect("top");
        assert!((top - 2.03).abs() < 1e-6, "top {top}");
        // At rest the same model tops at 2.0.
        let rest = resolve_morphs(&model, &[]).expect("resolve rest");
        let top = body_top(&model, &rest.mesh_weights).expect("rest top");
        assert!((top - 2.0).abs() < 1e-6, "rest top {top}");
    }

    #[test]
    fn missing_morph_is_measured_missing_and_changes_nothing() {
        let model = model_with_smile();
        let reqs = vec![MorphRequest {
            name: "Fac_No_Such_Morph".to_string(),
            weight: 1.0,
        }];
        let resolved = resolve_morphs(&model, &reqs).expect("resolve");
        assert_eq!(resolved.missing, vec!["Fac_No_Such_Morph".to_string()]);
        assert_eq!(resolved.mesh_weights[0], vec![0.0]);
        assert_eq!(resolved.measured[0].max_displacement_m, 0.0);
        assert!(resolved.measured[0].missing);
        let row = serde_json::to_value(&resolved.measured[0]).expect("row json");
        assert_eq!(row["missing"], serde_json::json!(true));
        // A present morph serializes WITHOUT the missing
        // key (the oracle's shape).
        let reqs = vec![MorphRequest {
            name: "Fac_Mth_Smile".to_string(),
            weight: 0.5,
        }];
        let resolved = resolve_morphs(&model, &reqs).expect("resolve");
        let row = serde_json::to_value(&resolved.measured[0]).expect("row json");
        assert!(row.get("missing").is_none());
        assert!((resolved.measured[0].max_displacement_m - 0.025).abs() < 1e-9);
    }

    #[test]
    fn malformed_morphs_are_named_refusals() {
        assert!(parse_morphs("not json").is_err());
        assert!(parse_morphs("{}").is_err());
        assert!(parse_morphs("[{\"name\": 3, \"weight\": 1.0}]").is_err());
        assert!(parse_morphs("[{\"name\": \"Fac_Mth_Smile\"}]").is_err());
        assert_eq!(parse_morphs("[]").expect("empty").len(), 0);
    }

    #[test]
    fn no_body_mesh_is_a_named_refusal() {
        let mut model = model_with_smile();
        model.meshes[0].name = "Test_Torso".to_string();
        assert!(resolve_morphs(&model, &[]).is_err());
        assert!(body_top(&model, &[vec![], vec![]]).is_err());
    }

    #[test]
    fn outfit_end_hidden_rest_shown() {
        let mut model = model_with_smile();
        model.meshes.push(mesh("Test_OutfitEnd"));
        assert_eq!(visible_meshes(&model), vec![true, true, false]);
    }
}
