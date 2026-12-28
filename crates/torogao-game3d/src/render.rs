//! The render bridge (spec §8): world → render3d packets.
//! Static pieces and `mesh` entities become set pieces;
//! the *player* actor is the frame's skinned actor (the
//! backend's PackedScene carries a single skin — the
//! stated v1 limit in GT2-DESIGN §3; other actors are
//! simulated fully and drawn in bind pose as set pieces).
//! Pieces are re-packed per call: a proof-grade path, not
//! a frame loop (named in the design).

use std::collections::BTreeMap;

use torogao_render3d::backend::{DrawFrame, RenderBackend, RenderedFrame, pack_scene};
use torogao_render3d::math::{Mat4, V3};
use torogao_render3d::model::{Model, default_visible_meshes};
use torogao_render3d::setscene::{ArcScene, DirectionalLight, SetMaterial, SetPiece};

use crate::error::{Game3dError, Result};
use crate::spec::{Component, Geometry};
use crate::world::World;

fn box_geometry(size: [f64; 3]) -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<u32>) {
    let (hx, hy, hz) = (size[0] / 2.0, size[1] / 2.0, size[2] / 2.0);
    // Six faces, outward normals, CCW seen from outside.
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        (
            [0.0, 0.0, 1.0],
            [
                [-1.0, -1.0, 1.0],
                [1.0, -1.0, 1.0],
                [1.0, 1.0, 1.0],
                [-1.0, 1.0, 1.0],
            ],
        ),
        (
            [0.0, 0.0, -1.0],
            [
                [1.0, -1.0, -1.0],
                [-1.0, -1.0, -1.0],
                [-1.0, 1.0, -1.0],
                [1.0, 1.0, -1.0],
            ],
        ),
        (
            [1.0, 0.0, 0.0],
            [
                [1.0, -1.0, 1.0],
                [1.0, -1.0, -1.0],
                [1.0, 1.0, -1.0],
                [1.0, 1.0, 1.0],
            ],
        ),
        (
            [-1.0, 0.0, 0.0],
            [
                [-1.0, -1.0, -1.0],
                [-1.0, -1.0, 1.0],
                [-1.0, 1.0, 1.0],
                [-1.0, 1.0, -1.0],
            ],
        ),
        (
            [0.0, 1.0, 0.0],
            [
                [-1.0, 1.0, 1.0],
                [1.0, 1.0, 1.0],
                [1.0, 1.0, -1.0],
                [-1.0, 1.0, -1.0],
            ],
        ),
        (
            [0.0, -1.0, 0.0],
            [
                [-1.0, -1.0, -1.0],
                [1.0, -1.0, -1.0],
                [1.0, -1.0, 1.0],
                [-1.0, -1.0, 1.0],
            ],
        ),
    ];
    let mut positions = Vec::with_capacity(24);
    let mut normals = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for (normal, corners) in faces {
        let base = positions.len() as u32;
        for c in corners {
            positions.push([c[0] * hx as f32, c[1] * hy as f32, c[2] * hz as f32]);
            normals.push(normal);
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (positions, normals, indices)
}

/// Geometry pulled from a model: positions, normals,
/// indices, and the named node's world matrix.
type MeshGeometry = (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<u32>, Mat4);

fn mesh_geometry(models: &BTreeMap<String, Model>, source: &str) -> Result<MeshGeometry> {
    let (path, name) = source.split_once('#').ok_or_else(|| Game3dError::Render {
        msg: format!("mesh geometry `{source}` is not \"<source>#<mesh-name>\""),
    })?;
    let model = models.get(path).ok_or_else(|| Game3dError::Render {
        msg: format!("model `{path}` not supplied to the render bridge"),
    })?;
    let mesh = model.mesh_named(name).ok_or_else(|| Game3dError::Render {
        msg: format!("mesh `{name}` not in model `{path}`"),
    })?;
    // The mesh node's world transform within the model.
    let node_idx = mesh.node;
    let mut chain = vec![node_idx];
    let mut cur = node_idx;
    while let Some(p) = model.nodes[cur].parent {
        chain.push(p);
        cur = p;
    }
    let mut world = Mat4::IDENTITY;
    for &i in chain.iter().rev() {
        world = world.multiply(model.nodes[i].local);
    }
    Ok((
        mesh.positions.clone(),
        mesh.normals.clone(),
        mesh.indices.clone(),
        world,
    ))
}

fn set_piece(
    name: &'static str,
    geometry: (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<u32>),
    model: Mat4,
    material: &crate::spec::Material,
) -> SetPiece {
    SetPiece {
        name,
        positions: geometry.0,
        normals: geometry.1,
        indices: geometry.2,
        material: SetMaterial {
            albedo: [
                material.albedo[0] as f32,
                material.albedo[1] as f32,
                material.albedo[2] as f32,
            ],
            roughness: material.roughness as f32,
            emission: [
                material.emission[0] as f32,
                material.emission[1] as f32,
                material.emission[2] as f32,
            ],
            emission_strength: material.emission_strength as f32,
        },
        model,
        is_toy: false,
        // The material's toon binding, when the scene
        // authored one (E4): the piece shades by render3d's
        // shared ramp in the set pass. Absent = legacy path.
        toon: material.toon.map(|t| torogao_render3d::setscene::SetToon {
            material_id: t.material_id,
            ao: t.ao as f32,
            spec: t.spec as f32,
            metal: t.metal as f32,
            outline_width: t.outline_width as f32,
            outline_color: [
                t.outline_color[0] as f32,
                t.outline_color[1] as f32,
                t.outline_color[2] as f32,
            ],
        }),
        visible_from: 0,
        visible_until: u32::MAX,
    }
}

/// SetPiece names are `&'static str` in render3d; the
/// bridge's pieces are structural (room, actor-i, mesh-i),
/// so names come from a fixed table by role — the name is
/// a label for render3d's census, not document data.
fn piece_name(slot: usize) -> &'static str {
    const NAMES: [&str; 32] = [
        "game3d-piece-0",
        "game3d-piece-1",
        "game3d-piece-2",
        "game3d-piece-3",
        "game3d-piece-4",
        "game3d-piece-5",
        "game3d-piece-6",
        "game3d-piece-7",
        "game3d-piece-8",
        "game3d-piece-9",
        "game3d-piece-10",
        "game3d-piece-11",
        "game3d-piece-12",
        "game3d-piece-13",
        "game3d-piece-14",
        "game3d-piece-15",
        "game3d-piece-16",
        "game3d-piece-17",
        "game3d-piece-18",
        "game3d-piece-19",
        "game3d-piece-20",
        "game3d-piece-21",
        "game3d-piece-22",
        "game3d-piece-23",
        "game3d-piece-24",
        "game3d-piece-25",
        "game3d-piece-26",
        "game3d-piece-27",
        "game3d-piece-28",
        "game3d-piece-29",
        "game3d-piece-30",
        "game3d-piece-31",
    ];
    NAMES[slot % NAMES.len()]
}

/// World transform (matrix) of an entity, from the sim.
fn entity_world_mat(world: &World, idx: usize) -> Mat4 {
    let mut chain = vec![idx];
    let mut cur = idx;
    while let Some(p) = &world.scene_entities()[cur].parent {
        cur = world.entity_index(p).expect("parent validated at load");
        chain.push(cur);
    }
    let mut m = Mat4::IDENTITY;
    for &i in chain.iter().rev() {
        m = m.multiply(world.ent_transform(i).mat4());
    }
    m
}

/// Render the world once through `backend` at `w`×`h`.
/// `models` maps GLB source paths (as named in the scene)
/// to loaded render3d models.
pub fn render_world(
    world: &World,
    models: &BTreeMap<String, Model>,
    backend: &mut dyn RenderBackend,
    width: u32,
    height: u32,
) -> Result<RenderedFrame> {
    let scene = world.scene_ref();
    let mut pieces: Vec<SetPiece> = Vec::new();
    let mut slot = 0usize;
    for piece in &scene.pieces {
        let geometry = match &piece.geometry {
            Geometry::Box(size) => box_geometry(*size),
            Geometry::Mesh(src) => {
                let (p, n, i, _) = mesh_geometry(models, src)?;
                (p, n, i)
            }
        };
        pieces.push(set_piece(
            piece_name(slot),
            geometry,
            piece.transform.mat4(),
            &piece.material,
        ));
        slot += 1;
    }
    // Entities: mesh components and non-player skinned
    // actors (bind pose) as set pieces.
    let player = world.player_index();
    for (i, e) in scene.entities.iter().enumerate() {
        if !world.ent_active(i) {
            continue;
        }
        for c in &e.components {
            match c {
                Component::Mesh { geometry, material } => {
                    let g = match geometry {
                        Geometry::Box(size) => box_geometry(*size),
                        Geometry::Mesh(src) => {
                            let (p, n, ix, _) = mesh_geometry(models, src)?;
                            (p, n, ix)
                        }
                    };
                    pieces.push(set_piece(
                        piece_name(slot),
                        g,
                        entity_world_mat(world, i),
                        material,
                    ));
                    slot += 1;
                }
                Component::SkinnedActor {
                    model,
                    toon: actor_toon,
                    ..
                } if i != player => {
                    let m = models.get(model).ok_or_else(|| Game3dError::Render {
                        msg: format!("model `{model}` not supplied to the render bridge"),
                    })?;
                    let base = entity_world_mat(world, i);
                    for mesh in &m.meshes {
                        let mut chain = vec![mesh.node];
                        let mut cur = mesh.node;
                        while let Some(p) = m.nodes[cur].parent {
                            chain.push(p);
                            cur = p;
                        }
                        let mut node_world = Mat4::IDENTITY;
                        for &ni in chain.iter().rev() {
                            node_world = node_world.multiply(m.nodes[ni].local);
                        }
                        let mat = &m.materials[mesh.material];
                        pieces.push(set_piece(
                            piece_name(slot),
                            (
                                mesh.positions.clone(),
                                mesh.normals.clone(),
                                mesh.indices.clone(),
                            ),
                            base.multiply(node_world),
                            &crate::spec::Material {
                                albedo: [
                                    f64::from(mat.base_color[0]),
                                    f64::from(mat.base_color[1]),
                                    f64::from(mat.base_color[2]),
                                ],
                                roughness: f64::from(mat.roughness),
                                emission: [0.0; 3],
                                emission_strength: 0.0,
                                // The actor's own toon
                                // binding (P4), when the
                                // scene authored one; absent
                                // keeps the legacy path.
                                toon: *actor_toon,
                            },
                        ));
                        slot += 1;
                    }
                }
                _ => {}
            }
        }
    }

    // The player's model is the packed (skinned) model.
    let player_model_path = scene.entities[player]
        .components
        .iter()
        .find_map(|c| match c {
            Component::SkinnedActor { model, .. } => Some(model.clone()),
            _ => None,
        })
        .ok_or_else(|| Game3dError::Render {
            msg: "player entity has no skinned_actor component".into(),
        })?;
    let player_model = models
        .get(&player_model_path)
        .ok_or_else(|| Game3dError::Render {
            msg: format!("model `{player_model_path}` not supplied to the render bridge"),
        })?;

    let cam = world.camera();
    let view = view_matrix(cam.pos, cam.look);
    let fov_y = scene.camera.fov_y_deg();
    let tan_y = (fov_y.to_radians() / 2.0).tan();
    let tan_x = tan_y * (f64::from(width) / f64::from(height));
    let arc = ArcScene {
        world: [
            scene.background[0] as f32,
            scene.background[1] as f32,
            scene.background[2] as f32,
        ],
        sun: DirectionalLight {
            to_light: v3(scene.sun.dir),
            energy: scene.sun.energy as f32,
        },
        fill: DirectionalLight {
            to_light: v3(scene.fill.dir),
            energy: scene.fill.energy as f32,
        },
        view,
        tan_half_x: tan_x,
        tan_half_y: tan_y,
        near: 0.1,
        far: 200.0,
        pieces,
        local_lights: Vec::new(),
    };
    let mut packed = pack_scene(player_model, &arc);
    // Painted-texture authoring (P5): when the scene
    // authored its toon textures, they become the packed
    // scene's toon data — the set pieces' shared ramp and
    // the character path's contract textures are the
    // authored ones, not the backend dummies. Absent =
    // `pack_scene`'s None, bit-identical.
    if let Some(data) = &scene.toon_textures {
        packed.toon = Some(data.clone());
    }
    // The player's toon binding (P4): the backend's
    // character path — toon shading and the inverted-hull
    // outline pass, which gates on toon data with a
    // positive outline width — draws for the actor only
    // when the packed scene carries toon data. The
    // binding carries the outline width: over the scene's
    // authored textures (P5) it overrides just the width;
    // without them it fills the toon data with the
    // contract's neutral solids (the same shapes
    // render3d's own test fixtures build: an identity
    // white ramp, a packed row naming material 0) and the
    // contract defaults, so the actor shades by the
    // shared ramp. No binding and no authored textures =
    // `packed.toon` stays `None` = the legacy path,
    // bit-identical.
    let player_toon = scene.entities[player]
        .components
        .iter()
        .find_map(|c| match c {
            Component::SkinnedActor { toon, .. } => *toon,
            _ => None,
        });
    if let Some(t) = player_toon {
        if let Some(data) = &mut packed.toon {
            data.settings.outline_width_m = t.outline_width as f32;
            data.validate()
                .map_err(|e| Game3dError::Render { msg: e.to_string() })?;
        } else {
            use torogao_render3d::toon::{
                RAMP_HEIGHT, RAMP_WIDTH, ToonData, ToonImage, ToonSettings, ToonTextures,
            };
            let solid = |w: u32, h: u32, px: [u8; 4]| {
                ToonImage::solid(w, h, px).map_err(|e| Game3dError::Render { msg: e.to_string() })
            };
            let toon = ToonData {
                textures: ToonTextures {
                    packed: solid(4, 4, [200, 100, 0, 0])?,
                    ramp: solid(RAMP_WIDTH, RAMP_HEIGHT, [255, 255, 255, 255])?,
                    face_sdf: solid(4, 4, [128, 0, 0, 0])?,
                    sphere: solid(4, 4, [255, 255, 255, 255])?,
                    params: None,
                },
                settings: ToonSettings {
                    outline_width_m: t.outline_width as f32,
                    ..ToonSettings::default()
                },
            };
            toon.validate()
                .map_err(|e| Game3dError::Render { msg: e.to_string() })?;
            packed.toon = Some(toon);
        }
    }

    // Joint matrices: evaluated pose over the player's
    // model, in the player's world transform.
    let pose = world.player_pose()?;
    let mut locals: Vec<Mat4> = player_model.nodes.iter().map(|n| n.local).collect();
    for (bone_name, bone_pose) in &pose {
        if let Some(node_idx) = player_model.node_named(bone_name) {
            locals[node_idx] =
                Mat4::from_trs(bone_pose.translation, bone_pose.rotation, bone_pose.scale);
        }
    }
    let mut worlds = vec![Mat4::IDENTITY; player_model.nodes.len()];
    let mut order: Vec<usize> = (0..player_model.nodes.len()).collect();
    order.sort_by_key(|&i| node_depth(player_model, i));
    for &i in &order {
        worlds[i] = match player_model.nodes[i].parent {
            Some(p) => worlds[p].multiply(locals[i]),
            None => locals[i],
        };
    }
    let entity_mat = entity_world_mat(world, player);
    let joint_matrices: Vec<[f32; 16]> = player_model
        .skin
        .joints
        .iter()
        .enumerate()
        .map(|(j, &node)| {
            entity_mat
                .multiply(worlds[node])
                .multiply(player_model.skin.inverse_bind[j])
                .to_f32_cols()
        })
        .collect();
    let draw = DrawFrame {
        frame: world.tick_count() as u32,
        joint_matrices,
        mesh_weights: player_model
            .meshes
            .iter()
            .map(|m| m.default_weights.clone())
            .collect(),
        visible_meshes: default_visible_meshes(player_model),
        include_set: true,
        toy_model: Mat4::IDENTITY,
        jiggle_offsets: None,
    };
    backend
        .upload_scene(&packed, width, height)
        .map_err(|e| Game3dError::Render { msg: e.to_string() })?;
    let mut frame = backend
        .render_frame(&draw)
        .map_err(|e| Game3dError::Render { msg: e.to_string() })?;
    // Screen-space grade (P5): applied over the finished
    // frame when the scene binds one. Absent = the frame
    // returns untouched, bit-identical.
    if let Some(grade) = &scene.grade {
        crate::grade::apply_grade(&mut frame.rgba, frame.width, frame.height, grade);
    }
    Ok(frame)
}

fn node_depth(model: &Model, mut idx: usize) -> usize {
    let mut d = 0;
    while let Some(p) = model.nodes[idx].parent {
        d += 1;
        idx = p;
    }
    d
}

fn v3(a: [f64; 3]) -> V3 {
    V3::new(a[0], a[1], a[2])
}

/// World → camera view matrix (glTF space, camera looks
/// along its −Z) — the still bins' formulation.
fn cross(a: V3, b: V3) -> V3 {
    V3::new(
        a.y * b.z - a.z * b.y,
        a.z * b.x - a.x * b.z,
        a.x * b.y - a.y * b.x,
    )
}

pub fn view_matrix(eye: V3, target: V3) -> Mat4 {
    let forward = target.minus(eye).normalized();
    let up = V3::new(0.0, 1.0, 0.0);
    let right = cross(forward, up).normalized();
    let true_up = cross(right, forward);
    Mat4::from_rows([
        [right.x, right.y, right.z, -right.dot(eye)],
        [true_up.x, true_up.y, true_up.z, -true_up.dot(eye)],
        [-forward.x, -forward.y, -forward.z, forward.dot(eye)],
        [0.0, 0.0, 0.0, 1.0],
    ])
}
