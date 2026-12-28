//! scene-3d/1: the hierarchical scene document — Phase 1
//! of the clean-room 3D capability programme (record:
//! `cleanroom-3d-capability-20261211/RECORD.md`).
//!
//! One JSON document describes a whole composed scene: a
//! node hierarchy (parented transforms composing into
//! world matrices) whose nodes are set `piece`s
//! (procedural primitives or GLB geometry), one staged
//! `character`, `light`s (the directional Sun/Fill pair
//! plus point/spot interior practicals), named `camera`s,
//! and `anchor`s — named empties that exist purely as
//! staging markers (the mechanism both reference builds
//! use: camera positions and character pins are authored
//! transforms in the set, not code constants).
//!
//! The loader validates fail-closed (the env-set/1 idiom:
//! `deny_unknown_fields`, every violation a typed error
//! naming the node or field, never a default and never a
//! panic) and builds the engine's [`ArcScene`] — this
//! module EXTENDS the arc scene rather than replacing it:
//! pieces land in `ArcScene::pieces` with their world
//! matrices, locals in `ArcScene::local_lights`, and
//! env-set/1 documents keep loading through
//! [`crate::envset`] unchanged.
//!
//! Authoring space is glTF space throughout (the
//! renderer's native space): positions in metres,
//! `rotation_deg` an XYZ euler in degrees (R = Rz*Ry*Rx,
//! the setscene convention), scale per-axis. A node's
//! world matrix is `parent_world * local_TRS`, composed
//! through every ancestor.
//!
//! The by-hand surface for Phase 1 IS this document: a
//! scene is authored by writing the JSON (the fixture at
//! `tests/fixtures/scene3d/lounge.scene3d.json` is the
//! worked example) and rendered by the `scene3d-still`
//! bin. The hand editor is a Phase-2 remainder, named in
//! `docs/capabilities.md`.
//!
//! Phase-1 scope, stated plainly: at most ONE character
//! node per scene (multi-character staging is Phase 2);
//! cameras are static (direction is Phase 2); point/spot
//! lights cast no shadows (the sun keeps the one shadow
//! map).

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;
use torogao_motion_clip::BoundClip;

use crate::backend::{DrawFrame, MAX_LOCAL_LIGHTS, PackedScene, pack_scene};
use crate::envset::{registry_allows_set_piece, view_matrix};
use crate::error::{RenderError, read_file};
use crate::math::{Mat4, V3};
use crate::model::{Model, load_model};
use crate::pose::{ArcPose, PrimaChannels, PrimaSkeleton, mesh_weights, parse_clip};
use crate::setscene::{
    ArcScene, DirectionalLight, LocalLight, LocalLightKind, SetMaterial, SetPiece, SetToon,
    convert_geometry, cube_indices, cube_normals, cube_positions, cylinder, euler_xyz, torus,
    uv_sphere,
};

/// The document format this loader accepts.
pub const SCENE3D_FORMAT: &str = "scene-3d/1";

/// The plate camera's tangents (the arc scene's lens),
/// the default when a camera declares no lens of its own.
/// Mirrors `crate::envset`'s defaults.
const PLATE_TAN_HALF_X: f64 = 0.4 / 1.444_444_417_953_491_2;
const PLATE_TAN_HALF_Y: f64 = 0.5 / 1.444_444_417_953_491_2;

fn doc_err(detail: impl std::fmt::Display) -> RenderError {
    RenderError::Document(format!("scene-3d: {detail}"))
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

// ----------------------------------------------------------------
// Document schema (all structs deny unknown fields).

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SceneDoc {
    format: String,
    scene_id: String,
    render: Option<RenderSpec>,
    active_camera: String,
    /// The named lighting group (a node id, typically the
    /// anchor the rig's lights are parented under). A
    /// label of record: the rig is the scene's lights.
    lighting_group: Option<String>,
    /// Ambient (world) colour, linear.
    world: Option<[f64; 3]>,
    warm_cool: Option<f64>,
    /// The cel shading spec (SK-0702 law, `crate::cel`),
    /// in the cel-spec/1 field shape — the same data a
    /// cel-spec file carries. Absent = the scene packs
    /// without cel data, bit-identical to before this
    /// wiring (the cel follow-on, 2026-12-25).
    cel: Option<crate::cel::CelSpec>,
    nodes: Vec<NodeSpec>,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(deny_unknown_fields)]
struct RenderSpec {
    width: u32,
    height: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeSpec {
    id: String,
    kind: String,
    parent: Option<String>,
    position: Option<[f64; 3]>,
    /// Euler XYZ, degrees.
    rotation_deg: Option<[f64; 3]>,
    scale: Option<[f64; 3]>,
    // piece
    shape: Option<String>,
    glb: Option<String>,
    tube_ratio: Option<f64>,
    material: Option<MaterialSpec>,
    toon: Option<ToonSpec>,
    // character
    pose: Option<PoseSpec>,
    // light
    light_type: Option<String>,
    role: Option<String>,
    to_light: Option<[f64; 3]>,
    color: Option<[f64; 3]>,
    energy: Option<f64>,
    range: Option<f64>,
    inner_deg: Option<f64>,
    outer_deg: Option<f64>,
    /// Spot only: aim at this node's world position.
    look_at: Option<String>,
    group: Option<u8>,
    // camera (world-space when present)
    eye: Option<[f64; 3]>,
    target: Option<[f64; 3]>,
    up: Option<[f64; 3]>,
    lens: Option<LensSpec>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MaterialSpec {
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PoseSpec {
    /// "rest" (the named static pose: the GLB's own rest
    /// pose) or "clip" (a motion-clip reference).
    kind: String,
    clip: Option<String>,
    skeleton: Option<String>,
    channels: Option<String>,
    frame: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LensSpec {
    tan_half_x: Option<f64>,
    tan_half_y: Option<f64>,
    fov_y_deg: Option<f64>,
}

// ----------------------------------------------------------------
// Loaded forms.

/// A character staged into the scene: her model, her
/// world placement, and the per-frame draw data with the
/// placement already composed into the joint matrices —
/// the staging act, replacing the alone-under-plate-rig
/// pattern for composed scenes.
#[derive(Debug)]
pub struct StagedCharacter {
    pub node_id: String,
    pub model: Model,
    /// The character node's world matrix.
    pub world: Mat4,
    /// Joint matrices (placement * world * inverse-bind),
    /// skin order, ready for a [`DrawFrame`].
    pub joint_matrices: Vec<[f32; 16]>,
    pub mesh_weights: Vec<Vec<f32>>,
    pub visible_meshes: Vec<bool>,
}

impl StagedCharacter {
    /// The draw packet for the staged frame (the set
    /// draws; the Toy matrix is identity — scene pieces
    /// carry their own world matrices).
    pub fn draw_frame(&self) -> DrawFrame {
        DrawFrame {
            jiggle_offsets: None,
            frame: 0,
            joint_matrices: self.joint_matrices.clone(),
            mesh_weights: self.mesh_weights.clone(),
            visible_meshes: self.visible_meshes.clone(),
            include_set: true,
            toy_model: Mat4::IDENTITY,
        }
    }
}

/// A loaded scene-3d/1 scene: the engine scene plus the
/// document-level values the caller still needs.
#[derive(Debug)]
pub struct Scene3d {
    pub scene: ArcScene,
    pub scene_id: String,
    pub render_width: u32,
    pub render_height: u32,
    pub warm_cool: f32,
    pub active_camera: String,
    pub lighting_group: Option<String>,
    /// The document's cel spec, validated at load and
    /// carried to the pack: [`Scene3d::pack`] populates
    /// `PackedScene.cel` from it. `None` when the
    /// document carries no cel block.
    pub cel: Option<crate::cel::CelSpec>,
    /// Every named camera: id -> view matrix.
    pub cameras: Vec<(String, Mat4)>,
    /// Every anchor: id -> world matrix (staging markers,
    /// readable by callers that place things by name).
    pub anchors: Vec<(String, Mat4)>,
    pub character: Option<StagedCharacter>,
}

impl Scene3d {
    /// Pack the composed scene for the backend boundary:
    /// the staged character's model (or an empty model
    /// when the scene stages nobody) plus the set.
    /// `pack_scene` leaves `PackedScene.cel` as `None`;
    /// the document's cel block, when present, is
    /// populated here — before this wiring only the
    /// cel_still route filled that field, by hand.
    pub fn pack(&self) -> PackedScene {
        let mut packed = match &self.character {
            Some(character) => pack_scene(&character.model, &self.scene),
            None => pack_scene(&empty_model(), &self.scene),
        };
        packed.cel = self.cel.clone();
        packed
    }

    /// The draw packet for the proof frame.
    pub fn draw_frame(&self) -> DrawFrame {
        match &self.character {
            Some(character) => character.draw_frame(),
            None => DrawFrame {
                jiggle_offsets: None,
                frame: 0,
                joint_matrices: Vec::new(),
                mesh_weights: Vec::new(),
                visible_meshes: Vec::new(),
                include_set: true,
                toy_model: Mat4::IDENTITY,
            },
        }
    }
}

fn empty_model() -> Model {
    Model {
        meshes: Vec::new(),
        nodes: Vec::new(),
        skin: crate::model::Skin {
            name: String::new(),
            joints: Vec::new(),
            inverse_bind: Vec::new(),
        },
        materials: Vec::new(),
        albedos: Vec::new(),
    }
}

// ----------------------------------------------------------------
// Hierarchy resolution.

/// A node's local TRS as a matrix (glTF space).
fn local_matrix(spec: &NodeSpec) -> Result<Mat4, RenderError> {
    let id = &spec.id;
    let position = spec.position.unwrap_or([0.0; 3]);
    let rotation = spec.rotation_deg.unwrap_or([0.0; 3]);
    let scale = spec.scale.unwrap_or([1.0; 3]);
    if !finite3(position) {
        return Err(doc_err(format!("node {id}: position is not finite")));
    }
    if !finite3(rotation) {
        return Err(doc_err(format!("node {id}: rotation is not finite")));
    }
    if !finite3(scale) || scale.contains(&0.0) {
        return Err(doc_err(format!(
            "node {id}: scale components must be nonzero and finite"
        )));
    }
    let deg = std::f64::consts::PI / 180.0;
    let q = euler_xyz([rotation[0] * deg, rotation[1] * deg, rotation[2] * deg]);
    Ok(Mat4::from_trs(position, [q.x, q.y, q.z, q.w], scale))
}

/// Resolve every node's world matrix, refusing unknown
/// parents and parent cycles by name.
fn world_matrices(doc: &SceneDoc) -> Result<BTreeMap<String, Mat4>, RenderError> {
    let by_id: BTreeMap<&str, &NodeSpec> = doc.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut worlds: BTreeMap<String, Mat4> = BTreeMap::new();
    let mut visiting: Vec<String> = Vec::new();
    fn resolve(
        id: &str,
        by_id: &BTreeMap<&str, &NodeSpec>,
        worlds: &mut BTreeMap<String, Mat4>,
        visiting: &mut Vec<String>,
    ) -> Result<Mat4, RenderError> {
        if let Some(world) = worlds.get(id) {
            return Ok(*world);
        }
        if visiting.iter().any(|v| v == id) {
            return Err(doc_err(format!(
                "parent cycle through node {id} (chain: {})",
                visiting.join(" -> ")
            )));
        }
        let spec = by_id[id];
        visiting.push(id.to_string());
        let local = local_matrix(spec)?;
        let world = match &spec.parent {
            Some(parent) => {
                if !by_id.contains_key(parent.as_str()) {
                    return Err(doc_err(format!(
                        "node {id}: parent {parent:?} does not exist"
                    )));
                }
                let parent_world = resolve(parent, by_id, worlds, visiting)?;
                parent_world.multiply(local)
            }
            None => local,
        };
        visiting.pop();
        worlds.insert(id.to_string(), world);
        Ok(world)
    }
    for node in &doc.nodes {
        resolve(&node.id, &by_id, &mut worlds, &mut visiting)?;
    }
    Ok(worlds)
}

/// World matrices of a GLB model's own node forest
/// (parents first), for GLB set pieces and rest poses.
fn model_node_worlds(model: &Model) -> Vec<Mat4> {
    let mut worlds = vec![Mat4::IDENTITY; model.nodes.len()];
    let mut state = vec![0_u8; model.nodes.len()];
    fn visit(node: usize, model: &Model, state: &mut [u8], worlds: &mut [Mat4]) {
        if state[node] != 0 {
            return;
        }
        state[node] = 1;
        worlds[node] = match model.nodes[node].parent {
            Some(parent) => {
                visit(parent, model, state, worlds);
                worlds[parent].multiply(model.nodes[node].local)
            }
            None => model.nodes[node].local,
        };
    }
    for node in 0..model.nodes.len() {
        visit(node, model, &mut state, &mut worlds);
    }
    worlds
}

/// SetPiece names are `&'static str` (the arc's pieces are
/// compile-time literals); a document's names are
/// process-lifetime scene data, leaked deliberately and
/// bounded by the piece count — the env-set/1 loader's
/// stated convention.
fn leak_name(name: &str) -> &'static str {
    Box::leak(name.to_string().into_boxed_str())
}

// ----------------------------------------------------------------
// Node builders.

fn build_material(spec: &NodeSpec) -> Result<SetMaterial, RenderError> {
    let id = &spec.id;
    let m = spec
        .material
        .as_ref()
        .ok_or_else(|| doc_err(format!("piece {id}: material is required")))?;
    if m.albedo.iter().any(|c| !(0.0..=1.5).contains(c)) {
        return Err(doc_err(format!(
            "piece {id}: albedo components outside 0..=1.5"
        )));
    }
    if !(0.0..=1.0).contains(&m.roughness) {
        return Err(doc_err(format!("piece {id}: roughness outside 0..=1")));
    }
    let emission_strength = m.emission_strength.unwrap_or(0.0);
    if !(0.0..=16.0).contains(&emission_strength) {
        return Err(doc_err(format!(
            "piece {id}: emission_strength outside 0..=16"
        )));
    }
    Ok(SetMaterial {
        albedo: m.albedo,
        roughness: m.roughness,
        emission: m.emission.unwrap_or([0.0; 3]),
        emission_strength,
    })
}

fn build_toon(spec: &NodeSpec) -> Result<Option<SetToon>, RenderError> {
    let id = &spec.id;
    match &spec.toon {
        None => Ok(None),
        Some(t) => {
            if !registry_allows_set_piece(t.material_id) {
                let reason = if t.material_id > 15 {
                    "outside the registry's 0..=15"
                } else {
                    "character-only (1 = face, 2 = hair are anatomy, not materials)"
                };
                return Err(doc_err(format!(
                    "piece {id}: material_id {} refused — {reason}",
                    t.material_id
                )));
            }
            for (what, v) in [("ao", t.ao), ("spec", t.spec), ("metal", t.metal)] {
                if !(0.0..=1.0).contains(&v) {
                    return Err(doc_err(format!("piece {id}: toon {what} outside 0..=1")));
                }
            }
            // Outline (P4): the width bound is the character
            // contract's own (ToonSettings, 0..=0.05 m); the
            // ink colour is a linear RGB in 0..=1 per channel.
            if !(0.0..=0.05).contains(&t.outline_width) {
                return Err(doc_err(format!(
                    "piece {id}: toon outline_width outside 0..=0.05"
                )));
            }
            if t.outline_color.iter().any(|c| !(0.0..=1.0).contains(c)) {
                return Err(doc_err(format!(
                    "piece {id}: toon outline_color channel outside 0..=1"
                )));
            }
            Ok(Some(SetToon {
                material_id: t.material_id,
                ao: t.ao,
                spec: t.spec,
                metal: t.metal,
                outline_width: t.outline_width,
                outline_color: t.outline_color,
            }))
        }
    }
}

/// One `piece` node -> one or more engine set pieces (a
/// GLB piece contributes one piece per GLB mesh).
fn build_piece(
    spec: &NodeSpec,
    world: Mat4,
    base_dir: &Path,
) -> Result<Vec<SetPiece>, RenderError> {
    let id = &spec.id;
    match (&spec.shape, &spec.glb) {
        (Some(_), Some(_)) => Err(doc_err(format!(
            "piece {id}: shape and glb are alternatives, not both"
        ))),
        (None, None) => Err(doc_err(format!(
            "piece {id}: a piece needs a shape or a glb"
        ))),
        (Some(shape), None) => {
            if spec.shape.as_deref() != Some("torus") && spec.tube_ratio.is_some() {
                return Err(doc_err(format!("piece {id}: tube_ratio is torus-only")));
            }
            // Procedural primitives at unit size, shaped
            // by the world matrix — the arc's convention,
            // with the geometry converted to glTF space
            // exactly as env-set/1 does.
            let (positions, normals, indices) = match shape.as_str() {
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
                            "piece {id}: tube_ratio {tube} outside 0..1"
                        )));
                    }
                    let (p, n, i) = torus(1.0, tube, 64, 16);
                    let (p, n) = convert_geometry(&p, &n);
                    (p, n, i)
                }
                other => {
                    return Err(doc_err(format!(
                        "piece {id}: unknown shape {other:?} (box|cylinder|sphere|torus)"
                    )));
                }
            };
            Ok(vec![SetPiece {
                name: leak_name(id),
                positions,
                normals,
                indices,
                material: build_material(spec)?,
                model: world,
                is_toy: false,
                toon: build_toon(spec)?,
                visible_from: 0,
                visible_until: u32::MAX,
            }])
        }
        (None, Some(glb)) => {
            if spec.tube_ratio.is_some() {
                return Err(doc_err(format!(
                    "piece {id}: tube_ratio belongs to procedural tori, not glb pieces"
                )));
            }
            let bytes = read_file(&base_dir.join(glb))?;
            let model = load_model(&bytes)?;
            if model.meshes.is_empty() {
                return Err(doc_err(format!(
                    "piece {id}: glb {glb:?} carries no meshes"
                )));
            }
            let worlds = model_node_worlds(&model);
            let mut pieces = Vec::with_capacity(model.meshes.len());
            for mesh in &model.meshes {
                let material = &model.materials[mesh.material];
                pieces.push(SetPiece {
                    name: leak_name(&format!("{id}/{}", mesh.name)),
                    positions: mesh.positions.clone(),
                    normals: mesh.normals.clone(),
                    indices: mesh.indices.clone(),
                    material: SetMaterial {
                        albedo: [
                            material.base_color[0],
                            material.base_color[1],
                            material.base_color[2],
                        ],
                        roughness: material.roughness,
                        emission: [0.0; 3],
                        emission_strength: 0.0,
                    },
                    model: world.multiply(worlds[mesh.node]),
                    is_toy: false,
                    toon: None,
                    visible_from: 0,
                    visible_until: u32::MAX,
                });
            }
            Ok(pieces)
        }
    }
}

/// The rest pose (the named static pose `rest`): joint
/// matrices from the GLB's own node locals, composed
/// through the placement — the model's bind pose, staged.
fn rest_joint_matrices(model: &Model, placement: Mat4) -> Vec<[f32; 16]> {
    let worlds = model_node_worlds(model);
    model
        .skin
        .joints
        .iter()
        .enumerate()
        .map(|(joint, &node)| {
            placement
                .multiply(worlds[node])
                .multiply(model.skin.inverse_bind[joint])
                .to_f32_cols()
        })
        .collect()
}

/// Load and stage one `character` node.
fn build_character(
    spec: &NodeSpec,
    world: Mat4,
    base_dir: &Path,
) -> Result<StagedCharacter, RenderError> {
    let id = &spec.id;
    let glb = spec
        .glb
        .as_deref()
        .ok_or_else(|| doc_err(format!("character {id}: glb is required")))?;
    let pose = spec
        .pose
        .as_ref()
        .ok_or_else(|| doc_err(format!("character {id}: pose is required")))?;
    if !matches!(pose.kind.as_str(), "rest" | "clip") {
        return Err(doc_err(format!(
            "character {id}: unknown pose kind {:?} (rest|clip)",
            pose.kind
        )));
    }
    let bytes = read_file(&base_dir.join(glb))?;
    let model = load_model(&bytes)?;
    if model.skin.joints.is_empty() {
        return Err(doc_err(format!(
            "character {id}: glb {glb:?} carries no skin — nothing to stage"
        )));
    }
    let (joint_matrices, mesh_weights) = match pose.kind.as_str() {
        "rest" => {
            if pose.clip.is_some() || pose.skeleton.is_some() || pose.channels.is_some() {
                return Err(doc_err(format!(
                    "character {id}: the rest pose takes no clip/skeleton/channels"
                )));
            }
            let weights = model
                .meshes
                .iter()
                .map(|m| m.default_weights.clone())
                .collect();
            (rest_joint_matrices(&model, world), weights)
        }
        "clip" => {
            let (clip_ref, skeleton_ref, channels_ref) =
                match (&pose.clip, &pose.skeleton, &pose.channels) {
                    (Some(c), Some(s), Some(h)) => (c, s, h),
                    _ => {
                        return Err(doc_err(format!(
                            "character {id}: a clip pose needs clip, skeleton and channels"
                        )));
                    }
                };
            let frame = pose.frame.unwrap_or(0);
            let skeleton = PrimaSkeleton::from_bytes(read_file(&base_dir.join(skeleton_ref))?)?;
            let channels = PrimaChannels::from_bytes(&read_file(&base_dir.join(channels_ref))?)?;
            let clip = parse_clip(&read_file(&base_dir.join(clip_ref))?)?;
            if frame >= clip.frames {
                return Err(doc_err(format!(
                    "character {id}: pose frame {frame} outside the clip's {} frames",
                    clip.frames
                )));
            }
            let bound = BoundClip::bind(&clip, &skeleton, &channels)
                .map_err(|e| doc_err(format!("character {id}: clip bind: {e:?}")))?;
            // plate_frames == clip.frames makes the arc
            // host mapping 1:1 (clip time == frame).
            let arc_pose = ArcPose::prepare(&skeleton, &model, &clip, clip.frames)?;
            let evaluated = arc_pose.evaluate_plate_frame(&bound, frame)?;
            let joints = arc_pose
                .joint_matrices(&model, &evaluated)
                .iter()
                .map(|m| world.multiply(*m).to_f32_cols())
                .collect();
            let weights = model
                .meshes
                .iter()
                .map(|mesh| {
                    mesh_weights(
                        &mesh.target_names,
                        &mesh.default_weights,
                        &evaluated.channels,
                        None,
                    )
                })
                .collect();
            (joints, weights)
        }
        other => {
            return Err(doc_err(format!(
                "character {id}: unknown pose kind {other:?} (rest|clip)"
            )));
        }
    };
    let visible_meshes = vec![true; model.meshes.len()];
    Ok(StagedCharacter {
        node_id: id.clone(),
        model,
        world,
        joint_matrices,
        mesh_weights,
        visible_meshes,
    })
}

// ----------------------------------------------------------------
// Lights and cameras.

struct Rig {
    sun: Option<DirectionalLight>,
    fill: Option<DirectionalLight>,
    locals: Vec<LocalLight>,
}

fn build_light(
    spec: &NodeSpec,
    world: Mat4,
    worlds: &BTreeMap<String, Mat4>,
    rig: &mut Rig,
) -> Result<(), RenderError> {
    let id = &spec.id;
    let light_type = spec
        .light_type
        .as_deref()
        .ok_or_else(|| doc_err(format!("light {id}: light_type is required")))?;
    let energy = spec.energy.unwrap_or(1.0);
    if !energy.is_finite() || energy < 0.0 {
        return Err(doc_err(format!(
            "light {id}: energy must be finite and >= 0"
        )));
    }
    let color = spec.color.unwrap_or([1.0, 1.0, 1.0]);
    if !finite3(color) || color.iter().any(|c| !(0.0..=16.0).contains(c)) {
        return Err(doc_err(format!(
            "light {id}: color components must be finite and in 0..=16"
        )));
    }
    let group = spec.group.unwrap_or(1);
    if group >= 16 {
        return Err(doc_err(format!("light {id}: group {group} outside 0..16")));
    }
    match light_type {
        "directional" => {
            let role = spec
                .role
                .as_deref()
                .ok_or_else(|| doc_err(format!("light {id}: a directional needs a role")))?;
            let to_light = spec
                .to_light
                .ok_or_else(|| doc_err(format!("light {id}: a directional needs to_light")))?;
            let light = DirectionalLight {
                to_light: unit(to_light, &format!("light {id} to_light"))?,
                energy: energy as f32,
            };
            let slot = match role {
                "sun" => &mut rig.sun,
                "fill" => &mut rig.fill,
                other => {
                    return Err(doc_err(format!(
                        "light {id}: unknown directional role {other:?} (sun|fill)"
                    )));
                }
            };
            if slot.is_some() {
                return Err(doc_err(format!(
                    "light {id}: the scene already has a {role} — one sun and one fill"
                )));
            }
            *slot = Some(light);
            Ok(())
        }
        "point" | "spot" => {
            if rig.locals.len() >= MAX_LOCAL_LIGHTS {
                return Err(doc_err(format!(
                    "light {id}: more than {MAX_LOCAL_LIGHTS} local lights — the packet bound"
                )));
            }
            let range = spec
                .range
                .ok_or_else(|| doc_err(format!("light {id}: a {light_type} needs a range")))?;
            if !range.is_finite() || range <= 0.0 {
                return Err(doc_err(format!("light {id}: range must be finite and > 0")));
            }
            let position = world.translation();
            let (kind, direction, inner_cos, outer_cos) = if light_type == "point" {
                if spec.inner_deg.is_some() || spec.outer_deg.is_some() || spec.look_at.is_some() {
                    return Err(doc_err(format!(
                        "light {id}: cone angles and look_at are spot-only"
                    )));
                }
                (LocalLightKind::Point, V3::new(0.0, 0.0, 0.0), 1.0, -1.0)
            } else {
                let inner = spec
                    .inner_deg
                    .ok_or_else(|| doc_err(format!("light {id}: a spot needs inner_deg")))?;
                let outer = spec
                    .outer_deg
                    .ok_or_else(|| doc_err(format!("light {id}: a spot needs outer_deg")))?;
                if !(0.0..180.0).contains(&inner)
                    || !(0.0..=180.0).contains(&outer)
                    || inner >= outer
                {
                    return Err(doc_err(format!(
                        "light {id}: spot angles need 0 <= inner < outer <= 180, got {inner}/{outer}"
                    )));
                }
                let direction = match &spec.look_at {
                    Some(target_id) => {
                        let target_world = worlds.get(target_id).ok_or_else(|| {
                            doc_err(format!(
                                "light {id}: look_at node {target_id:?} does not exist"
                            ))
                        })?;
                        let tp = target_world.translation();
                        unit(
                            [tp.x - position.x, tp.y - position.y, tp.z - position.z],
                            &format!("light {id} look_at"),
                        )?
                    }
                    // The node's own forward: local -Z
                    // through the world rotation (glTF
                    // convention).
                    None => world.transform_vector(V3::new(0.0, 0.0, -1.0)).normalized(),
                };
                let deg = std::f64::consts::PI / 180.0;
                (
                    LocalLightKind::Spot,
                    direction,
                    (inner * deg).cos() as f32,
                    (outer * deg).cos() as f32,
                )
            };
            rig.locals.push(LocalLight {
                kind,
                position,
                color: [color[0] as f32, color[1] as f32, color[2] as f32],
                energy: energy as f32,
                range: range as f32,
                direction,
                inner_cos,
                outer_cos,
                group,
            });
            Ok(())
        }
        other => Err(doc_err(format!(
            "light {id}: unknown light_type {other:?} (directional|point|spot)"
        ))),
    }
}

/// One camera node's view matrix + lens tangents.
fn build_camera(
    spec: &NodeSpec,
    world: Mat4,
    render: &RenderSpec,
) -> Result<(Mat4, f64, f64), RenderError> {
    let id = &spec.id;
    let (eye, target, up) = match (&spec.eye, &spec.target, &spec.up) {
        (Some(eye), Some(target), up) => (*eye, *target, up.unwrap_or([0.0, 1.0, 0.0])),
        (None, None, _) => {
            // From the node's world transform: eye at the
            // translation, looking down local -Z, local
            // +Y up (the glTF camera convention).
            let eye = world.translation();
            let forward = world.transform_vector(V3::new(0.0, 0.0, -1.0)).normalized();
            let up = world.transform_vector(V3::new(0.0, 1.0, 0.0)).normalized();
            (
                [eye.x, eye.y, eye.z],
                [eye.x + forward.x, eye.y + forward.y, eye.z + forward.z],
                [up.x, up.y, up.z],
            )
        }
        _ => {
            return Err(doc_err(format!(
                "camera {id}: eye and target come as a pair (or neither, for a transform camera)"
            )));
        }
    };
    if !finite3(eye) || !finite3(target) || !finite3(up) {
        return Err(doc_err(format!(
            "camera {id}: eye/target/up must be finite"
        )));
    }
    // view_matrix divides by the cross products' lengths;
    // refuse the degenerate cases it would NaN on.
    let forward = [target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]];
    let flen = (forward[0] * forward[0] + forward[1] * forward[1] + forward[2] * forward[2]).sqrt();
    if flen < 1e-9 {
        return Err(doc_err(format!("camera {id}: eye and target coincide")));
    }
    let cross = [
        forward[1] * up[2] - forward[2] * up[1],
        forward[2] * up[0] - forward[0] * up[2],
        forward[0] * up[1] - forward[1] * up[0],
    ];
    let clen = (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt();
    if clen < 1e-9 * flen {
        return Err(doc_err(format!(
            "camera {id}: up is parallel to the view direction"
        )));
    }
    let (mut tan_half_x, mut tan_half_y) = (PLATE_TAN_HALF_X, PLATE_TAN_HALF_Y);
    if let Some(lens) = &spec.lens {
        if let Some(fov) = lens.fov_y_deg {
            if !(0.0..180.0).contains(&fov) {
                return Err(doc_err(format!(
                    "camera {id}: fov_y_deg {fov} outside 0..180"
                )));
            }
            tan_half_y = (fov * 0.5 * std::f64::consts::PI / 180.0).tan();
            tan_half_x = tan_half_y * f64::from(render.width) / f64::from(render.height);
        }
        if let Some(t) = lens.tan_half_x {
            tan_half_x = t;
        }
        if let Some(t) = lens.tan_half_y {
            tan_half_y = t;
        }
        if !(tan_half_x > 0.0
            && tan_half_x.is_finite()
            && tan_half_y > 0.0
            && tan_half_y.is_finite())
        {
            return Err(doc_err(format!(
                "camera {id}: lens tangents must be positive and finite"
            )));
        }
    }
    Ok((view_matrix(eye, target, up), tan_half_x, tan_half_y))
}

// ----------------------------------------------------------------
// The loader.

/// Load and validate a `scene-3d/1` document, building
/// the engine scene. Relative asset paths (piece and
/// character GLBs, clip pose files) resolve against
/// `base_dir` — the document's own directory, by the
/// caller's convention. Fail-closed: any violation is a
/// typed error naming the node or field, never a default.
pub fn load_scene3d(bytes: &[u8], base_dir: &Path) -> Result<Scene3d, RenderError> {
    let doc: SceneDoc = serde_json::from_slice(bytes)
        .map_err(|e| doc_err(format!("document does not parse: {e}")))?;
    if doc.format != SCENE3D_FORMAT {
        return Err(doc_err(format!(
            "format {:?} is not {SCENE3D_FORMAT:?}",
            doc.format
        )));
    }
    if doc.nodes.is_empty() {
        return Err(doc_err(
            "node list is empty — a scene with no nodes is not a scene",
        ));
    }
    // Duplicate ids refuse before anything resolves
    // through them.
    let mut seen = std::collections::BTreeSet::new();
    let mut character_count = 0_usize;
    for node in &doc.nodes {
        if node.kind == "character" {
            character_count += 1;
        }
        if !seen.insert(node.id.as_str()) {
            return Err(doc_err(format!("duplicate node id {:?}", node.id)));
        }
        match node.kind.as_str() {
            "piece" | "character" | "light" | "camera" | "anchor" => {}
            other => {
                return Err(doc_err(format!(
                    "node {:?}: unknown kind {other:?} (piece|character|light|camera|anchor)",
                    node.id
                )));
            }
        }
    }
    if character_count > 1 {
        return Err(doc_err(
            "scene-3d/1 Phase 1 stages at most one character \
             (multi-character staging is Phase 2)",
        ));
    }
    let render = doc.render.unwrap_or(RenderSpec {
        width: 640,
        height: 480,
    });
    if render.width == 0 || render.width > 4096 || render.height == 0 || render.height > 4096 {
        return Err(doc_err("render size outside 1..=4096"));
    }
    let warm_cool = doc.warm_cool.unwrap_or(0.0);
    if !(0.0..=1.0).contains(&warm_cool) {
        return Err(doc_err("warm_cool outside 0..=1"));
    }
    let world_colour = doc.world.unwrap_or([0.05, 0.045, 0.04]);
    if world_colour.iter().any(|c| !(0.0..=1.0).contains(c)) {
        return Err(doc_err("world components outside 0..=1"));
    }
    // The cel block is validated by the cel law itself:
    // an out-of-law spec is a typed document error here,
    // never a silent gradient at pack time.
    if let Some(cel) = &doc.cel {
        cel.validate()?;
    }
    if let Some(group) = &doc.lighting_group {
        if !seen.contains(group.as_str()) {
            return Err(doc_err(format!(
                "lighting_group {group:?} names no node in the scene"
            )));
        }
    }

    let worlds = world_matrices(&doc)?;

    let mut pieces: Vec<SetPiece> = Vec::new();
    let mut rig = Rig {
        sun: None,
        fill: None,
        locals: Vec::new(),
    };
    let mut cameras: Vec<(String, Mat4)> = Vec::new();
    let mut anchors: Vec<(String, Mat4)> = Vec::new();
    let mut character: Option<StagedCharacter> = None;
    let mut active: Option<(Mat4, f64, f64)> = None;
    for node in &doc.nodes {
        let world = worlds[&node.id];
        match node.kind.as_str() {
            "piece" => pieces.extend(build_piece(node, world, base_dir)?),
            "light" => build_light(node, world, &worlds, &mut rig)?,
            "camera" => {
                let built = build_camera(node, world, &render)?;
                if node.id == doc.active_camera {
                    active = Some(built);
                }
                cameras.push((node.id.clone(), built.0));
            }
            "anchor" => anchors.push((node.id.clone(), world)),
            "character" => {
                if character.is_some() {
                    return Err(doc_err(format!(
                        "character {:?}: scene-3d/1 Phase 1 stages at most one character \
                         (multi-character staging is Phase 2)",
                        node.id
                    )));
                }
                character = Some(build_character(node, world, base_dir)?);
            }
            _ => unreachable!("kinds were validated above"),
        }
    }
    if pieces.is_empty() && character.is_none() {
        return Err(doc_err(
            "the scene stages nothing: no pieces and no character",
        ));
    }
    let sun = rig.sun.ok_or_else(|| {
        doc_err("the scene has no sun — a directional light with role \"sun\" is required")
    })?;
    let fill = rig.fill.unwrap_or(DirectionalLight {
        to_light: V3::new(0.0, 1.0, 0.0),
        energy: 0.0,
    });
    let (view, tan_half_x, tan_half_y) = active.ok_or_else(|| {
        doc_err(format!(
            "active_camera {:?} names no camera node in the scene",
            doc.active_camera
        ))
    })?;
    let scene = ArcScene {
        world: [
            world_colour[0] as f32,
            world_colour[1] as f32,
            world_colour[2] as f32,
        ],
        sun,
        fill,
        view,
        tan_half_x,
        tan_half_y,
        near: 0.1,
        far: 1000.0,
        pieces,
        local_lights: rig.locals,
    };
    Ok(Scene3d {
        scene,
        scene_id: doc.scene_id.clone(),
        render_width: render.width,
        render_height: render.height,
        warm_cool: warm_cool as f32,
        active_camera: doc.active_camera.clone(),
        lighting_group: doc.lighting_group.clone(),
        cel: doc.cel.clone(),
        cameras,
        anchors,
        character,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setscene::{LocalLight, LocalLightKind, local_light_factor};

    const DOC: &str = r#"{
        "format": "scene-3d/1",
        "scene_id": "test.room",
        "render": { "width": 320, "height": 240 },
        "active_camera": "main",
        "lighting_group": "rig",
        "world": [0.05, 0.045, 0.04],
        "warm_cool": 0.3,
        "nodes": [
            { "id": "room", "kind": "anchor", "position": [1.0, 0.0, 0.0] },
            { "id": "floor", "kind": "piece", "parent": "room",
              "position": [0.0, -0.05, 0.0], "scale": [2.6, 0.05, 2.3],
              "shape": "box",
              "material": { "albedo": [0.16, 0.15, 0.14], "roughness": 0.9 },
              "toon": { "material_id": 3, "ao": 0.92, "spec": 0.0, "metal": 0.0 } },
            { "id": "rig", "kind": "anchor" },
            { "id": "sun", "kind": "light", "parent": "rig",
              "light_type": "directional", "role": "sun",
              "to_light": [-0.55, 0.62, 0.45], "energy": 2.6 },
            { "id": "fill", "kind": "light", "parent": "rig",
              "light_type": "directional", "role": "fill",
              "to_light": [0.65, 0.25, 0.35], "energy": 0.5 },
            { "id": "lamp", "kind": "light", "parent": "rig",
              "light_type": "point", "position": [0.0, 2.2, 0.5],
              "color": [1.0, 0.8, 0.6], "energy": 3.0, "range": 4.0 },
            { "id": "spot_target", "kind": "anchor", "position": [0.0, 0.0, 0.0] },
            { "id": "key_spot", "kind": "light", "parent": "rig",
              "light_type": "spot", "position": [1.5, 2.4, 1.5],
              "energy": 5.0, "range": 8.0, "inner_deg": 20.0, "outer_deg": 35.0,
              "look_at": "spot_target" },
            { "id": "main", "kind": "camera",
              "eye": [0.0, 1.5, 4.0], "target": [0.0, 1.0, 0.0], "up": [0.0, 1.0, 0.0] }
        ]
    }"#;

    fn load(doc: &str) -> Result<Scene3d, RenderError> {
        load_scene3d(doc.as_bytes(), Path::new("."))
    }

    fn mutated(old: &str, new: &str) -> Vec<u8> {
        DOC.replacen(old, new, 1).into_bytes()
    }

    // -- validation half ----------------------------------

    #[test]
    fn well_formed_scene_builds_with_hierarchy() {
        let scene = load(DOC).expect("test scene loads");
        assert_eq!(scene.scene_id, "test.room");
        assert_eq!(scene.active_camera, "main");
        assert_eq!(scene.lighting_group.as_deref(), Some("rig"));
        assert_eq!(scene.cameras.len(), 1);
        assert_eq!(scene.anchors.len(), 3);
        // The floor is parented under `room` at x+1: its
        // world translation composes through the parent.
        assert_eq!(scene.scene.pieces.len(), 1);
        let t = scene.scene.pieces[0].model.translation();
        assert!((t.x - 1.0).abs() < 1e-9, "composed x, got {}", t.x);
        assert!((t.y + 0.05).abs() < 1e-9, "composed y, got {}", t.y);
        // The rig: sun + fill directionals, point + spot locals.
        assert!((scene.scene.sun.energy - 2.6).abs() < 1e-6);
        assert!((scene.scene.fill.energy - 0.5).abs() < 1e-6);
        assert_eq!(scene.scene.local_lights.len(), 2);
        let point = scene.scene.local_lights[0];
        assert_eq!(point.kind, LocalLightKind::Point);
        assert!((point.range - 4.0).abs() < 1e-6);
        let spot = scene.scene.local_lights[1];
        assert_eq!(spot.kind, LocalLightKind::Spot);
        // look_at aims the spot at the origin from
        // (1.5, 2.4, 1.5): direction is the normalised
        // negation of the position.
        let len = (1.5_f64 * 1.5 + 2.4 * 2.4 + 1.5 * 1.5).sqrt();
        assert!((spot.direction.x + 1.5 / len).abs() < 1e-5);
        assert!((spot.direction.y + 2.4 / len).abs() < 1e-5);
        assert!(spot.inner_cos > spot.outer_cos, "cone cosines ordered");
    }

    /// The base document plus a cel block in the
    /// cel-spec/1 field shape (the law's default spec
    /// with one material).
    fn doc_with_cel() -> String {
        DOC.replacen(
            "\"warm_cool\": 0.3,",
            "\"warm_cool\": 0.3,\n        \"cel\": {\n            \"enabled\": true, \"steps\": 3,\n            \"thresholds\": [0.12, 0.30, 0.0],\n            \"gain\": 0.85, \"raw_max\": 1.0,\n            \"ratios\": [0.78, 0.58, 0.36],\n            \"spec_threshold\": 0.5, \"shadow_hue_shift_deg\": 0.0,\n            \"outline_width_m\": 0.006, \"outline_ink_factor\": 0.22,\n            \"outline_color\": [0.02, 0.02, 0.03],\n            \"materials\": [ { \"name\": \"skin\", \"base\": [0.92, 0.72, 0.58] } ]\n        },",
            1,
        )
    }

    #[test]
    fn cel_block_rides_the_document_into_the_pack() {
        let scene = load(&doc_with_cel()).expect("scene with a cel block loads");
        let cel = scene.cel.clone().expect("the cel spec is carried");
        assert!(cel.enabled);
        assert_eq!(cel.steps, 3);
        assert_eq!(cel.materials.len(), 1);
        assert_ne!(cel.uniforms(), [[0.0; 4]; 4], "enabled rows are nonzero");
        // The pack carries it: the scene-data route now
        // populates PackedScene.cel, where pack_scene
        // alone leaves None (before this wiring only
        // cel_still filled the field, by hand).
        let packed = scene.pack();
        assert_eq!(packed.cel, scene.cel);
        assert_eq!(
            packed.cel.as_ref().map(|c| c.uniforms()),
            Some(cel.uniforms())
        );
    }

    #[test]
    fn no_cel_block_packs_without_cel() {
        let scene = load(DOC).expect("base scene loads");
        assert!(scene.cel.is_none());
        assert!(scene.pack().cel.is_none());
    }

    #[test]
    fn out_of_law_cel_block_is_refused_at_load() {
        // Steps 5 is outside the law's tables (2, 3, 4):
        // the load refuses by the cel law's own error.
        let doc = doc_with_cel().replacen("\"steps\": 3", "\"steps\": 5", 1);
        let err = load(&doc).expect_err("out-of-law cel block refuses");
        assert!(
            err.to_string().contains("cel spec"),
            "error names the cel spec: {err}"
        );
    }

    #[test]
    fn twin_loads_are_identical() {
        let a = load(DOC).expect("first");
        let b = load(DOC).expect("second");
        assert_eq!(a.scene.pieces.len(), b.scene.pieces.len());
        assert_eq!(a.scene.pieces[0].model.m, b.scene.pieces[0].model.m);
        assert_eq!(a.scene.local_lights, b.scene.local_lights);
        assert_eq!(a.scene.view.m, b.scene.view.m);
    }

    #[test]
    fn transform_camera_reads_its_node() {
        let doc = DOC.replacen(
            r#"{ "id": "main", "kind": "camera",
              "eye": [0.0, 1.5, 4.0], "target": [0.0, 1.0, 0.0], "up": [0.0, 1.0, 0.0] }"#,
            r#"{ "id": "main", "kind": "camera", "position": [0.0, 1.5, 4.0],
              "rotation_deg": [0.0, 180.0, 0.0] }"#,
            1,
        );
        let scene = load_scene3d(doc.as_bytes(), Path::new(".")).expect("transform camera loads");
        // Looking down -Z rotated 180 about Y = looking
        // toward +Z from (0, 1.5, 4): the origin-side
        // point (0,1,0)... the view matrix must move the
        // eye to the origin.
        let eye_view = scene.scene.view.transform_point(V3::new(0.0, 1.5, 4.0));
        assert!(
            eye_view.length() < 1e-9,
            "eye maps to origin, got {eye_view:?}"
        );
        // Rotated 180 about Y, the camera looks toward
        // +Z: the point one metre ahead of it (z = 5)
        // lands at view z = -1 (in front), where the
        // eye/target camera of the base document — which
        // looks toward -Z — would put it at +1 (behind).
        let ahead = scene.scene.view.transform_point(V3::new(0.0, 1.5, 5.0));
        assert!(
            (ahead.z + 1.0).abs() < 1e-9,
            "ahead maps to -1, got {ahead:?}"
        );
    }

    #[test]
    fn rest_pose_joint_matrices_compose_the_placement() {
        // A one-joint model: joint node at (0, 1, 0),
        // identity inverse-bind. Placed at (2, 0, 0), the
        // joint matrix translates by (2, 1, 0).
        let model = Model {
            meshes: Vec::new(),
            nodes: vec![crate::model::Node {
                name: "Root".to_string(),
                parent: None,
                children: Vec::new(),
                local: Mat4::from_trs([0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0], [1.0; 3]),
                translation: [0.0, 1.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0; 3],
                mesh: None,
            }],
            skin: crate::model::Skin {
                name: String::new(),
                joints: vec![0],
                inverse_bind: vec![Mat4::IDENTITY],
            },
            materials: Vec::new(),
            albedos: Vec::new(),
        };
        let placement = Mat4::from_trs([2.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0], [1.0; 3]);
        let joints = rest_joint_matrices(&model, placement);
        assert_eq!(joints.len(), 1);
        // Column-major: the translation rides elements
        // 12..14.
        assert!((joints[0][12] - 2.0).abs() < 1e-6, "x: {}", joints[0][12]);
        assert!((joints[0][13] - 1.0).abs() < 1e-6, "y: {}", joints[0][13]);
    }

    #[test]
    fn local_light_cpu_mirror_matches_the_stated_windows() {
        let point = LocalLight {
            kind: LocalLightKind::Point,
            position: V3::new(0.0, 2.0, 0.0),
            color: [1.0; 3],
            energy: 3.0,
            range: 4.0,
            direction: V3::new(0.0, 0.0, 0.0),
            inner_cos: 1.0,
            outer_cos: -1.0,
            group: 1,
        };
        // Halfway to the range edge: (1 - 0.5)^2 = 0.25.
        let (to_light, atten) = local_light_factor(&point, V3::new(0.0, 0.0, 0.0));
        assert!((atten - 0.25).abs() < 1e-6, "atten {atten}");
        assert!((to_light.y - 1.0).abs() < 1e-9);
        // At and beyond the range: exactly zero.
        let (_, atten) = local_light_factor(&point, V3::new(0.0, -2.0, 0.0));
        assert_eq!(atten, 0.0);
        let (_, atten) = local_light_factor(&point, V3::new(0.0, -3.0, 0.0));
        assert_eq!(atten, 0.0);
        // Spot cone: straight down the axis = full; at
        // 90 degrees off-axis = zero (outer 35 degrees).
        let spot = LocalLight {
            kind: LocalLightKind::Spot,
            direction: V3::new(0.0, -1.0, 0.0),
            inner_cos: (20.0_f64 * std::f64::consts::PI / 180.0).cos() as f32,
            outer_cos: (35.0_f64 * std::f64::consts::PI / 180.0).cos() as f32,
            ..point
        };
        let (_, atten) = local_light_factor(&spot, V3::new(0.0, 0.0, 0.0));
        assert!((atten - 0.25).abs() < 1e-6, "on-axis atten {atten}");
        let (_, atten) = local_light_factor(&spot, V3::new(2.0, 2.0, 0.0));
        assert_eq!(atten, 0.0, "off-cone atten {atten}");
    }

    #[test]
    fn env_set_1_still_loads_beside_scene_3d() {
        // Back-compat: the env-set/1 loader is untouched
        // by the scene-3d/1 extension of ArcScene.
        let doc = br#"{
            "format": "env-set/1", "env_id": "compat",
            "render": { "width": 64, "height": 64 },
            "camera_gltf": { "eye": [0.0, 1.5, 4.0], "target": [0.0, 1.0, 0.0], "up": [0.0, 1.0, 0.0] },
            "lights": { "sun_to_light_gltf": [0.0, 1.0, 0.0], "sun_energy": 1.0,
                        "fill_to_light_gltf": [0.0, 0.0, 1.0], "fill_energy": 0.5,
                        "world": [0.1, 0.1, 0.1], "warm_cool": 0.0 },
            "pieces": [ { "name": "F", "shape": "box", "position": [0.0, 0.0, 0.0],
                          "scale": [1.0, 1.0, 1.0],
                          "material": { "albedo": [0.5, 0.5, 0.5], "roughness": 0.5 } } ]
        }"#;
        let env = crate::envset::load_env_scene(doc).expect("env-set/1 loads");
        assert!(env.scene.local_lights.is_empty());
    }

    // -- adversarial half ---------------------------------

    #[test]
    fn duplicate_ids_and_cycles_refuse() {
        let bad = mutated("\"id\": \"fill\"", "\"id\": \"sun\"");
        let err = load_scene3d(&bad, Path::new(".")).expect_err("duplicate id refuses");
        assert!(err.to_string().contains("duplicate"), "{err}");
        // A two-node parent cycle (room -> floor -> room:
        // the floor already parents to room).
        let bad = mutated(
            "\"id\": \"room\", \"kind\": \"anchor\", \"position\": [1.0, 0.0, 0.0]",
            "\"id\": \"room\", \"kind\": \"anchor\", \"parent\": \"floor\", \"position\": [1.0, 0.0, 0.0]",
        );
        let err = load_scene3d(&bad, Path::new(".")).expect_err("cycle refuses");
        assert!(err.to_string().contains("cycle"), "{err}");
        // Unknown parent.
        let bad = mutated("\"parent\": \"room\"", "\"parent\": \"nowhere\"");
        assert!(load_scene3d(&bad, Path::new(".")).is_err());
    }

    #[test]
    fn unknown_kind_and_format_refuse() {
        let bad = mutated(
            "\"kind\": \"anchor\", \"position\": [1.0, 0.0, 0.0]",
            "\"kind\": \"portal\", \"position\": [1.0, 0.0, 0.0]",
        );
        let err = load_scene3d(&bad, Path::new(".")).expect_err("unknown kind refuses");
        assert!(err.to_string().contains("unknown kind"), "{err}");
        let bad = mutated("\"scene-3d/1\"", "\"scene-3d/2\"");
        assert!(load_scene3d(&bad, Path::new(".")).is_err());
        // Unknown top-level field (deny_unknown_fields).
        let bad = mutated(
            "\"scene_id\": \"test.room\"",
            "\"scene_id\": \"test.room\", \"bogus\": 1",
        );
        assert!(load_scene3d(&bad, Path::new(".")).is_err());
    }

    #[test]
    fn missing_or_wrong_camera_refuses() {
        let bad = mutated("\"active_camera\": \"main\"", "\"active_camera\": \"nope\"");
        let err = load_scene3d(&bad, Path::new(".")).expect_err("missing camera refuses");
        assert!(err.to_string().contains("active_camera"), "{err}");
        // Eye == target.
        let bad = mutated("\"target\": [0.0, 1.0, 0.0]", "\"target\": [0.0, 1.5, 4.0]");
        assert!(load_scene3d(&bad, Path::new(".")).is_err());
        // lighting_group naming no node.
        let bad = mutated(
            "\"lighting_group\": \"rig\"",
            "\"lighting_group\": \"nope\"",
        );
        assert!(load_scene3d(&bad, Path::new(".")).is_err());
    }

    #[test]
    fn light_parameter_violations_refuse() {
        // No sun at all.
        let bad = mutated("\"role\": \"sun\"", "\"role\": \"fill\"");
        let err = load_scene3d(&bad, Path::new(".")).expect_err("second fill, no sun");
        assert!(err.to_string().contains("fill"), "{err}");
        // Spot inner >= outer.
        let bad = mutated("\"inner_deg\": 20.0", "\"inner_deg\": 40.0");
        let err = load_scene3d(&bad, Path::new(".")).expect_err("inverted cone refuses");
        assert!(err.to_string().contains("inner"), "{err}");
        // Point range zero.
        let bad = mutated("\"range\": 4.0", "\"range\": 0.0");
        assert!(load_scene3d(&bad, Path::new(".")).is_err());
        // Point carrying cone angles.
        let bad = mutated(
            "\"color\": [1.0, 0.8, 0.6], \"energy\": 3.0, \"range\": 4.0",
            "\"color\": [1.0, 0.8, 0.6], \"energy\": 3.0, \"range\": 4.0, \"inner_deg\": 10.0",
        );
        assert!(load_scene3d(&bad, Path::new(".")).is_err());
        // Negative energy.
        let bad = mutated("\"energy\": 3.0", "\"energy\": -1.0");
        assert!(load_scene3d(&bad, Path::new(".")).is_err());
        // Spot look_at a missing node.
        let bad = mutated("\"look_at\": \"spot_target\"", "\"look_at\": \"ghost\"");
        assert!(load_scene3d(&bad, Path::new(".")).is_err());
    }

    #[test]
    fn local_light_bound_refuses() {
        // 17 point lights: one past the packet bound.
        let mut nodes = String::new();
        for i in 0..17 {
            nodes.push_str(&format!(
                "{{ \"id\": \"p{i}\", \"kind\": \"light\", \"light_type\": \"point\", \
                 \"position\": [0.0, 2.0, 0.0], \"energy\": 1.0, \"range\": 3.0 }},"
            ));
        }
        let doc = format!(
            "{{ \"format\": \"scene-3d/1\", \"scene_id\": \"x\", \"active_camera\": \"c\", \
             \"nodes\": [ \
               {{ \"id\": \"s\", \"kind\": \"light\", \"light_type\": \"directional\", \
                  \"role\": \"sun\", \"to_light\": [0.0, 1.0, 0.0], \"energy\": 1.0 }}, \
               {nodes} \
               {{ \"id\": \"f\", \"kind\": \"piece\", \"shape\": \"box\", \"scale\": [1.0, 1.0, 1.0], \
                  \"material\": {{ \"albedo\": [0.5, 0.5, 0.5], \"roughness\": 0.5 }} }}, \
               {{ \"id\": \"c\", \"kind\": \"camera\", \"eye\": [0.0, 1.0, 3.0], \
                  \"target\": [0.0, 0.0, 0.0] }} ] }}"
        );
        let err = load_scene3d(doc.as_bytes(), Path::new(".")).expect_err("17 locals refuse");
        assert!(err.to_string().contains("packet bound"), "{err}");
    }

    #[test]
    fn character_violations_refuse() {
        // Two characters: the Phase-1 bound, refused
        // before any file is read.
        let bad = mutated(
            "{ \"id\": \"main\", \"kind\": \"camera\",",
            "{ \"id\": \"a\", \"kind\": \"character\", \"glb\": \"a.glb\", \"pose\": { \"kind\": \"rest\" } },\n            { \"id\": \"b\", \"kind\": \"character\", \"glb\": \"b.glb\", \"pose\": { \"kind\": \"rest\" } },\n            { \"id\": \"main\", \"kind\": \"camera\",",
        );
        let err = load_scene3d(&bad, Path::new(".")).expect_err("two characters refuse");
        assert!(err.to_string().contains("Phase 2"), "{err}");
        // One character whose GLB does not exist: a typed
        // IO refusal, never a panic.
        let bad = mutated(
            "{ \"id\": \"main\", \"kind\": \"camera\",",
            "{ \"id\": \"a\", \"kind\": \"character\", \"glb\": \"no-such.glb\", \"pose\": { \"kind\": \"rest\" } },\n            { \"id\": \"main\", \"kind\": \"camera\",",
        );
        let err = load_scene3d(&bad, Path::new(".")).expect_err("missing glb refuses");
        assert!(matches!(err, RenderError::Io { .. }), "{err}");
        // Unknown pose kind.
        let bad = mutated(
            "{ \"id\": \"main\", \"kind\": \"camera\",",
            "{ \"id\": \"a\", \"kind\": \"character\", \"glb\": \"no-such.glb\", \"pose\": { \"kind\": \"dance\" } },\n            { \"id\": \"main\", \"kind\": \"camera\",",
        );
        let err = load_scene3d(&bad, Path::new(".")).expect_err("bad pose refuses");
        assert!(err.to_string().contains("pose"), "{err}");
    }

    #[test]
    fn piece_violations_refuse() {
        // Unknown shape.
        let bad = mutated("\"shape\": \"box\"", "\"shape\": \"prism\"");
        assert!(load_scene3d(&bad, Path::new(".")).is_err());
        // Character-only toon ID on a piece.
        let bad = mutated("\"material_id\": 3", "\"material_id\": 1");
        assert!(load_scene3d(&bad, Path::new(".")).is_err());
        // Zero scale on a node.
        let bad = mutated("\"scale\": [2.6, 0.05, 2.3]", "\"scale\": [2.6, 0.0, 2.3]");
        assert!(load_scene3d(&bad, Path::new(".")).is_err());
        // GLB piece naming a missing file.
        let bad = mutated("\"shape\": \"box\",", "\"glb\": \"no-such.glb\",");
        assert!(load_scene3d(&bad, Path::new(".")).is_err());
    }
}
