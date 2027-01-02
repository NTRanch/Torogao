//! The backend boundary. Everything the API-agnostic
//! layers produce is packed into the plain-data packets of
//! this module; a backend consumes packets and returns
//! pixels. No GPU handle types appear in the packets, and
//! no scene/pose/shading logic lives below the boundary —
//! so a second backend (the wgpu path the analysis
//! originally sketched) could implement [`RenderBackend`]
//! as a swap rather than a rewrite. Rung 1 ships the
//! Vulkan backend only (D-1217).
//!
//! Boundary cost, as commissioned to report: the packets
//! cost one packing pass over data the loader already
//! holds in near-identical shape, and the trait is three
//! methods. The one Vulkan-leaning seam above the boundary
//! is the shader binding layout (set/binding numbers in
//! the GLSL sources) — SPIR-V is the shared currency, and
//! a wgpu backend would remap bindings at its own edge.

pub mod video;
pub mod mobile_project;
pub mod vulkan;

use crate::error::RenderError;
use crate::jiggle::JiggleSet;
use crate::math::{Mat4, V3};
use crate::model::Model;
use crate::morph::PackedMorphs;
use crate::setscene::{ArcScene, projection};
use crate::splat::PackedSplats;
use crate::toon::{ToonData, ToonImage};

/// One character mesh, upload-ready.
#[derive(Debug, Clone)]
pub struct PackedMesh {
    pub positions: Vec<[f32; 4]>,
    pub normals: Vec<[f32; 4]>,
    /// The PAINT set fed to the shader's albedo: COLOR_1
    /// when the mesh carries it, else COLOR_0. (Measured
    /// rung 1: on Prima's GLBs COLOR_0 is constant white
    /// and COLOR_1 is the paint — the builder baked even
    /// material base colours into it; see the proving
    /// test `color1_evidence`.)
    pub color0: Vec<[f32; 4]>,
    pub color1: Vec<[f32; 4]>,
    /// UV sets packed for the toon model: xy = TEXCOORD_0
    /// (face SDF space), zw = TEXCOORD_1 (packed-lightmap
    /// space). Zeros when the mesh carries no UVs.
    pub uv: Vec<[f32; 4]>,
    /// Planar UV set (GAP-4): xy = TEXCOORD_2, z = 1
    /// when the mesh carried TEXCOORD_2 else 0, w = 0.
    pub planar: Vec<[f32; 4]>,
    /// Shading (toon) normal set (GAP-8): TEXCOORD_3
    /// verbatim (xyz = bind-space direction, w =
    /// authored flag). All-zero when absent.
    pub toon_normal: Vec<[f32; 4]>,
    /// Outline rows (Amendment A4): xyz = outline normal
    /// (bind space), w = outline width from the RAW
    /// COLOR_0 alpha — the width channel lives in COLOR_0
    /// regardless of which colour set is the paint.
    pub outline: Vec<[f32; 4]>,
    /// Vertex-colour control rows (C-3 convention, see
    /// `crate::bakeset`): R outline width scale, G
    /// self-shadow threshold, B smooth-normal blend, A
    /// self-lit scale. Neutral rows for meshes without
    /// the `_CONTROL` attribute.
    pub control: Vec<[f32; 4]>,
    /// True when the paint came from COLOR_1 (the
    /// material base-colour factor is then already baked
    /// into the paint and must not multiply again).
    pub paint_from_color1: bool,
    /// True when COLOR_1's RGB is constant white: the
    /// paint carries no colour, so the material factor
    /// is the colour (the Blender pipeline's convention
    /// on the admitted pins) and must multiply after
    /// all. A coloured or varying paint keeps the
    /// factor dropped (the retrofit convention, where
    /// the paint already carries the factor).
    pub paint_is_white: bool,
    /// Joint indices widened to u32 (the shader reads
    /// uvec4).
    pub joints: Vec<[u32; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    pub morph_ranges: Vec<[u32; 2]>,
    pub morph_entry_target: Vec<u32>,
    pub morph_entry_dpos: Vec<[f32; 4]>,
    pub morph_entry_dnrm: Vec<[f32; 4]>,
    /// Index into `PackedScene::materials`.
    pub material: usize,
    pub vertex_count: u32,
    /// Morph target count (the per-frame weight array's
    /// length for this mesh).
    pub target_count: u32,
}

/// One set piece, upload-ready.
#[derive(Debug, Clone)]
pub struct PackedSetPiece {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    /// Draw data as uploaded: model matrix, normal-matrix
    /// columns, albedo/roughness, emission/strength.
    pub model: [f32; 16],
    pub normal_cols: [[f32; 4]; 3],
    pub albedo_rough: [f32; 4],
    pub emission: [f32; 4],
    /// Toon-contract constants (env-set/1): x = material ID
    /// (0..=15) or -1 for the legacy path, y = AO, z = spec,
    /// w = metal. `pack_scene` fills -1 for unbound pieces,
    /// so scenes authored before the binding existed upload
    /// the same shading inputs as before.
    pub toon: [f32; 4],
    /// Inverted-hull outline (P4): xyz = ink colour
    /// (linear), w = width in metres. `pack_scene` fills
    /// w = 0 for pieces without an outline binding, so
    /// pre-P4 scenes take the set-outline pass zero times
    /// and render bit-identical.
    pub outline: [f32; 4],
    pub is_toy: bool,
    pub visible_from: u32,
    pub visible_until: u32,
}

impl PackedSetPiece {
    pub fn visible(&self, frame: u32) -> bool {
        (self.visible_from..=self.visible_until).contains(&frame)
    }
}

/// One local (point/spot) interior light, upload-ready
/// (scene-3d/1 Phase 1). The packet form of
/// `setscene::LocalLight`; the backend transports the
/// array into the uniform block and selects nothing.
/// The bound is [`MAX_LOCAL_LIGHTS`]: documents validate
/// against it at load, and `pack_scene` truncates a
/// hand-built scene's list to it (a scene built in code
/// past the bound is a caller bug the loader cannot see;
/// the truncation is stated here, never silent in the
/// document path).
pub const MAX_LOCAL_LIGHTS: usize = 16;

/// One local light as the shaders consume it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PackedLocalLight {
    pub position: [f32; 3],
    pub color: [f32; 3],
    pub energy: f32,
    pub range: f32,
    /// Spot travel direction (unit); zero for points.
    pub direction: [f32; 3],
    pub inner_cos: f32,
    pub outer_cos: f32,
    /// 0 = point, 1 = spot.
    pub kind: u32,
    pub group: u8,
}

/// A flat material (mirrors `model::Material`).
#[derive(Debug, Clone, Copy)]
pub struct PackedMaterial {
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    /// Slot into `PackedScene::albedos` (Family B v2).
    pub albedo_slot: Option<usize>,
    /// Alpha-overlay blend class (the material's glTF
    /// `alphaMode` is BLEND): the backend draws this
    /// material's meshes in the alpha-overlay pass.
    pub alpha_overlay: bool,
}

/// What the character shader writes at the end of the
/// frame: the display transform (AgX + sRGB encode) for
/// a finished frame, or the raw linear colour for a
/// light-group contribution pass. Passes must stay
/// linear: the display transform is nonlinear, so it is
/// applied once, after the passes are summed (see
/// `crate::lightgroups`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputMode {
    Display,
    Linear,
}

/// The jiggle stage's static packet (V3): region
/// weights per packed mesh, in packed-mesh order,
/// vec4-packed in region order. Built by
/// [`pack_jiggle`] from a `torogao-jiggle/1` set.
#[derive(Debug, Clone)]
pub struct PackedJiggle {
    /// Region count (1..= `crate::jiggle::GPU_MAX_REGIONS`).
    pub region_count: usize,
    /// `mesh_weights[mesh][vertex]` = the vertex's region
    /// weights (slots past the region count are zero).
    pub mesh_weights: Vec<Vec<[f32; 4]>>,
}

/// The whole scene as packets.
#[derive(Debug, Clone)]
pub struct PackedScene {
    pub meshes: Vec<PackedMesh>,
    pub materials: Vec<PackedMaterial>,
    pub set_pieces: Vec<PackedSetPiece>,
    /// Column-major view-projection.
    pub view_proj: [f32; 16],
    /// Column-major view matrix (the toon model's sphere
    /// map samples by view-space normal).
    pub view: [f32; 16],
    /// Toon shading data (gap G1) when the scene shades
    /// with the toon model; `None` keeps the legacy
    /// half-Lambert + GGX path bit-identical. `pack_scene`
    /// leaves this `None`; a toon-aware caller fills it.
    pub toon: Option<ToonData>,
    /// Cel shading mode (SK-0702 law, `crate::cel`):
    /// the frozen cel spec for the toon path.
    /// `pack_scene` leaves this `None`; a cel-aware
    /// caller fills it. `None` (or a disabled spec)
    /// uploads zero cel rows, so the frame is the
    /// pre-cel frame bit-for-bit.
    pub cel: Option<crate::cel::CelSpec>,
    /// Skin material extension (Vulkan shader assets
    /// V1): the dynamic skin parameter block for the
    /// toon path (`crate::skin`). `pack_scene` leaves
    /// the neutral default — disabled, every dynamic
    /// value zero — which renders bit-identical to the
    /// pre-extension frame; a skin-aware caller fills
    /// it.
    pub skin: crate::skin::SkinSettings,
    /// Contact-AO extension (review item B1): the ray
    /// query parameter block (`crate::contactao`).
    /// `pack_scene` leaves the neutral default
    /// (disabled), which runs no AO work and renders
    /// bit-identical to the pre-extension frame; an
    /// AO-aware caller fills it. When enabled on a
    /// device without ray-query support the backend
    /// refuses the render by name rather than silently
    /// dropping the effect.
    pub ao: crate::contactao::AoSettings,
    /// Jiggle extension (V3): the `torogao-jiggle/1`
    /// stage's static data (`crate::jiggle`). `pack_scene`
    /// leaves this `None` — no jiggle work runs and the
    /// frame is bit-identical to the pre-extension frame;
    /// a jiggle-aware caller fills it via [`pack_jiggle`].
    /// Per-frame region offsets ride
    /// [`DrawFrame::jiggle_offsets`].
    pub jiggle: Option<PackedJiggle>,
    /// Thickness map for the skin transmission term
    /// (UV1 space, R = thickness), read when
    /// `skin.thickness_source` is Map; `None` uploads a
    /// white dummy (thickness 1) that the shader
    /// samples only in Map mode.
    pub skin_thickness_map: Option<ToonImage>,
    /// The character bake-set (C-3), resolved: the eleven
    /// named textures the toon path binds, defaults
    /// already substituted for absent slots (see
    /// `crate::bakeset`). `None` keeps every pre-C-3 path
    /// bit-identical — the backend binds the spec's
    /// defaults and the bake gate stays off. `pack_scene`
    /// leaves this `None`; a bake-aware caller fills it.
    pub bake_set: Option<crate::bakeset::ResolvedBakeSet>,
    /// The model's base-colour textures (Family B v2),
    /// carried from the decoded GLB by `pack_scene`. Each
    /// mesh's material selects its texture through
    /// `PackedMaterial::albedo_slot`; the character shader
    /// multiplies it into the albedo (the glTF base-colour
    /// rule) on both shading paths.
    pub albedos: Vec<ToonImage>,
    /// Local (point/spot) interior lights, packet form.
    /// Empty for every pre-scene-3d scene.
    pub local_lights: Vec<PackedLocalLight>,
    /// A Gaussian splat layer (environment/reference
    /// class), already projected and sorted for this
    /// scene's camera by `splat::pack_splats`. `None`
    /// keeps the render bit-identical to the pre-splat
    /// renderer; `pack_scene` leaves this `None` and a
    /// splat-aware caller fills it.
    pub splats: Option<PackedSplats>,
    /// A Gaussian splat layer carried as resident
    /// data for the GPU projection path (DESIGN.md
    /// §6.1): the backend projects and sorts it
    /// on-device per frame from this packet plus the
    /// per-frame transform/sequence state set through
    /// the trait below. Independent of `splats`: a
    /// scene may carry either packet, and the proving
    /// battery carries both (in separate uploads) to
    /// gate one against the other.
    pub splat_gpu: Option<crate::splat_gpu::PackedGpuSplats>,
    /// Direction to the sun + energy in w.
    pub sun: [f32; 4],
    /// The sun's light group (see `crate::lightgroups`:
    /// group 0 is the ambient group by definition, group
    /// 1 the default for untagged lights).
    pub sun_group: u8,
    /// Direction to the fill + energy in w.
    pub fill: [f32; 4],
    /// The fill's light group.
    pub fill_group: u8,
    /// Per-material-class light-group reception
    /// (light groups v2): one row per toon material id
    /// (the packet's material-class split — 0 skin,
    /// 1 face, 2 hair, 3 garment, 4..15 unnamed), each
    /// row the bitmask of groups the class receives
    /// (bit *g* set = the class receives group *g*).
    /// A refused group contributes exactly zero to the
    /// class, in the display render and in every
    /// contribution pass alike. The default — every
    /// bit set — is v1 behaviour bit-for-bit. The
    /// table is packet data; the backend transports it
    /// and selects nothing (see `crate::lightgroups`).
    pub reception: [u16; 16],
    /// World (ambient) colour.
    pub world: [f32; 4],
    /// Frame output mode (display vs linear pass).
    pub output_mode: OutputMode,
    /// Camera position, world space.
    pub camera_pos: [f32; 4],
    /// Background clear colour — the world colour through
    /// the display transform (what the plates show where
    /// no geometry covers the world).
    pub clear_rgba: [f32; 4],
    /// Joint count of the model's skin.
    pub joint_count: usize,
}

/// Per-frame draw packet.
#[derive(Debug, Clone)]
pub struct DrawFrame {
    pub frame: u32,
    /// Joint matrices (world * inverse-bind), skin order,
    /// column-major f32.
    pub joint_matrices: Vec<[f32; 16]>,
    /// Morph weights per mesh, in packed-mesh order.
    pub mesh_weights: Vec<Vec<f32>>,
    /// Which character meshes draw this frame.
    pub visible_meshes: Vec<bool>,
    /// Whether the set draws (false for the
    /// character-mask renders used by the comparison).
    pub include_set: bool,
    /// The Toy's model matrix this frame (glTF space).
    pub toy_model: Mat4,
    /// Per-frame jiggle region offsets (V3): this frame's
    /// applied (post-cap) offsets from
    /// `crate::jiggle::simulate`, one `[x, y, z, 0]` per
    /// region, in region order. `None` = zero offsets.
    /// A scene packed without jiggle data refuses a
    /// frame carrying offsets, by name — the stage is
    /// never silently dropped.
    pub jiggle_offsets: Option<Vec<[f32; 4]>>,
}

/// One rendered frame, read back: RGBA8, top row first.
#[derive(Debug, Clone)]
pub struct RenderedFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The boundary every backend implements.
pub trait RenderBackend {
    /// Human-readable device identification for the run
    /// manifest (determinism is per machine/adapter, R6).
    fn describe(&self) -> String;

    /// Upload a packed scene and size the offscreen
    /// targets (`width` x `height`).
    fn upload_scene(
        &mut self,
        scene: &PackedScene,
        width: u32,
        height: u32,
    ) -> Result<(), RenderError>;

    /// Render one frame offscreen and read it back.
    fn render_frame(&mut self, draw: &DrawFrame) -> Result<RenderedFrame, RenderError>;

    /// Set the GPU splat layer's transform for the
    /// next frames (Rung 5 animation: the frozen
    /// spec's motion keys, evaluated per frame by the
    /// caller). The resident records do not move;
    /// only the parameter block is rewritten. Backends
    /// without the GPU splat path (or scenes without
    /// the layer) reject it.
    fn set_splat_transform(
        &mut self,
        _transform: crate::splat::SplatTransform,
    ) -> Result<(), RenderError> {
        Err(RenderError::Backend(
            "this backend has no GPU splat layer to transform".to_string(),
        ))
    }

    /// Select which resident sequence frame the GPU
    /// splat layer projects next (Rung 5). Frame 0 is
    /// the layer's still.
    fn set_splat_sequence_frame(&mut self, _frame: usize) -> Result<(), RenderError> {
        Err(RenderError::Backend(
            "this backend has no GPU splat sequence to select".to_string(),
        ))
    }

    /// Run the GPU splat projection + sort for the
    /// current layer state and read the surviving
    /// projected records back, in draw order: the
    /// determinism gate's instrument (the records are
    /// compared against `splat::project_splats`).
    fn splat_gpu_snapshot(&mut self) -> Result<crate::splat_gpu::SplatGpuSnapshot, RenderError> {
        Err(RenderError::Backend(
            "this backend has no GPU splat layer to snapshot".to_string(),
        ))
    }

    /// Run the skinning path for one mesh and read the
    /// skinned positions/normals back (the cross-check's
    /// GPU side).
    fn skin_positions(
        &mut self,
        mesh_index: usize,
        joint_matrices: &[[f32; 16]],
        weights: &[f32],
    ) -> Result<SkinnedMesh, RenderError>;

    /// Contact AO (review item B1): run the ray-query
    /// occlusion pass over a plain triangle soup for a
    /// batch of (point, normal) samples and read the
    /// per-point occlusion back — the GPU mirror of
    /// `crate::contactao::occlusion_cpu_batch`, used by
    /// the trial's planted controls and the B3 bake.
    /// Backends without ray query refuse by name (the
    /// default); the effect is never silently dropped.
    fn ao_occlusion(
        &mut self,
        _triangles: &[crate::contactao::Triangle],
        _points: &[([f32; 3], [f32; 3])],
        _settings: &crate::contactao::AoSettings,
    ) -> Result<Vec<f32>, RenderError> {
        Err(RenderError::Backend(
            "contact AO is not supported by this backend".to_string(),
        ))
    }
}

/// One mesh's skinned output: (positions, normals), one
/// `[f32; 3]` per vertex.
pub type SkinnedMesh = (Vec<[f32; 3]>, Vec<[f32; 3]>);

/// Normal-matrix columns (inverse-transpose of the model
/// 3x3, as f32 vec4s) — for a 3x3, the inverse-transpose is
/// the cofactor matrix over the determinant.
fn normal_cols(model: Mat4) -> [[f32; 4]; 3] {
    let m = &model.m;
    // 3x3 entries a[row][col] from the 4x4's upper corner.
    let a = [[m[0], m[4], m[8]], [m[1], m[5], m[9]], [m[2], m[6], m[10]]];
    let cof = [
        [
            a[1][1] * a[2][2] - a[1][2] * a[2][1],
            a[1][2] * a[2][0] - a[1][0] * a[2][2],
            a[1][0] * a[2][1] - a[1][1] * a[2][0],
        ],
        [
            a[0][2] * a[2][1] - a[0][1] * a[2][2],
            a[0][0] * a[2][2] - a[0][2] * a[2][0],
            a[0][1] * a[2][0] - a[0][0] * a[2][1],
        ],
        [
            a[0][1] * a[1][2] - a[0][2] * a[1][1],
            a[0][2] * a[1][0] - a[0][0] * a[1][2],
            a[0][0] * a[1][1] - a[0][1] * a[1][0],
        ],
    ];
    let det = a[0][0] * cof[0][0] + a[0][1] * cof[0][1] + a[0][2] * cof[0][2];
    let inv_det = if det.abs() > 1e-15 { 1.0 / det } else { 0.0 };
    // Columns of the cofactor matrix / det.
    let mut cols = [[0.0_f32; 4]; 3];
    for col in 0..3 {
        for row in 0..3 {
            cols[col][row] = (cof[row][col] * inv_det) as f32;
        }
        cols[col][3] = 0.0;
    }
    cols
}

/// Recompute a packed set piece's draw data for a new
/// model matrix (the Toy, per frame).
pub fn piece_draw_data(
    model: Mat4,
    albedo: [f32; 3],
    roughness: f32,
    emission: [f32; 3],
    emission_strength: f32,
) -> ([f32; 16], [[f32; 4]; 3], [f32; 4], [f32; 4]) {
    (
        model.to_f32_cols(),
        normal_cols(model),
        [albedo[0], albedo[1], albedo[2], roughness],
        [emission[0], emission[1], emission[2], emission_strength],
    )
}

/// Pack the decoded model + arc scene into boundary
/// packets.
pub fn pack_scene(model: &Model, scene: &ArcScene) -> PackedScene {
    let mut meshes = Vec::with_capacity(model.meshes.len());
    for mesh in &model.meshes {
        let packed = PackedMorphs::pack(mesh);
        let widen = |rows: &[[f32; 3]]| -> Vec<[f32; 4]> {
            rows.iter().map(|v| [v[0], v[1], v[2], 0.0]).collect()
        };
        meshes.push(PackedMesh {
            positions: widen(&mesh.positions),
            normals: widen(&mesh.normals),
            color0: if mesh.has_color1 {
                mesh.color1.clone()
            } else {
                mesh.color0.clone()
            },
            color1: mesh.color1.clone(),
            uv: mesh
                .texcoord0
                .iter()
                .zip(&mesh.texcoord1)
                .map(|(uv0, uv1)| [uv0[0], uv0[1], uv1[0], uv1[1]])
                .collect(),
            planar: mesh
                .texcoord2
                .iter()
                .map(|uv2| {
                    [
                        uv2[0],
                        uv2[1],
                        if mesh.has_texcoord2 { 1.0 } else { 0.0 },
                        0.0,
                    ]
                })
                .collect(),
            toon_normal: mesh.toon_normal.clone(),
            outline: mesh
                .outline_normal
                .iter()
                .zip(&mesh.color0)
                .map(|(n, c)| [n[0], n[1], n[2], c[3]])
                .collect(),
            control: mesh.control.clone(),
            paint_from_color1: mesh.has_color1,
            paint_is_white: mesh.has_color1
                && mesh
                    .color1
                    .iter()
                    .all(|c| c[0] > 0.996 && c[1] > 0.996 && c[2] > 0.996),
            joints: mesh
                .joints
                .iter()
                .map(|j| {
                    [
                        u32::from(j[0]),
                        u32::from(j[1]),
                        u32::from(j[2]),
                        u32::from(j[3]),
                    ]
                })
                .collect(),
            weights: mesh.weights.clone(),
            indices: mesh.indices.clone(),
            morph_ranges: packed.ranges,
            morph_entry_target: packed.entry_target,
            morph_entry_dpos: packed.entry_dpos,
            morph_entry_dnrm: packed.entry_dnrm,
            material: mesh.material,
            vertex_count: mesh.vertex_count() as u32,
            target_count: mesh.targets.len() as u32,
        });
    }
    let materials = model
        .materials
        .iter()
        .map(|m| PackedMaterial {
            base_color: m.base_color,
            metallic: m.metallic,
            roughness: m.roughness,
            albedo_slot: m.albedo_slot,
            alpha_overlay: m.alpha_overlay,
        })
        .collect();
    let set_pieces = scene
        .pieces
        .iter()
        .map(|piece| {
            let (model_m, cols, albedo_rough, emission) = piece_draw_data(
                piece.model,
                piece.material.albedo,
                piece.material.roughness,
                piece.material.emission,
                piece.material.emission_strength,
            );
            PackedSetPiece {
                positions: piece.positions.clone(),
                normals: piece.normals.clone(),
                indices: piece.indices.clone(),
                model: model_m,
                normal_cols: cols,
                albedo_rough,
                emission,
                toon: match piece.toon {
                    Some(t) => [f32::from(t.material_id), t.ao, t.spec, t.metal],
                    None => [-1.0, 1.0, 0.0, 0.0],
                },
                outline: match piece.toon {
                    Some(t) => [
                        t.outline_color[0],
                        t.outline_color[1],
                        t.outline_color[2],
                        t.outline_width,
                    ],
                    None => [0.0; 4],
                },
                is_toy: piece.is_toy,
                visible_from: piece.visible_from,
                visible_until: piece.visible_until,
            }
        })
        .collect();
    let view_proj = projection(scene).multiply(scene.view).to_f32_cols();
    let camera_world = scene.view.inverse();
    let camera_pos = camera_world.translation();
    let clear = crate::setscene::display_transform_mirror(scene.world);
    PackedScene {
        meshes,
        materials,
        set_pieces,
        view_proj,
        view: scene.view.to_f32_cols(),
        toon: None,
        cel: None,
        // Skin extension (V1): pack_scene authors no
        // skin block; the neutral default (disabled)
        // is the pre-extension behaviour.
        skin: crate::skin::SkinSettings::default(),
        // Contact-AO extension (B1): pack_scene authors
        // no AO block; the neutral default (disabled)
        // is the pre-extension behaviour.
        ao: crate::contactao::AoSettings::default(),
        jiggle: None,
        skin_thickness_map: None,
        bake_set: None,
        albedos: model.albedos.clone(),
        local_lights: scene
            .local_lights
            .iter()
            .take(MAX_LOCAL_LIGHTS)
            .map(|l| PackedLocalLight {
                position: l.position.to_f32(),
                color: l.color,
                energy: l.energy,
                range: l.range,
                direction: l.direction.to_f32(),
                inner_cos: l.inner_cos,
                outer_cos: l.outer_cos,
                kind: match l.kind {
                    crate::setscene::LocalLightKind::Point => 0,
                    crate::setscene::LocalLightKind::Spot => 1,
                },
                group: l.group,
            })
            .collect(),
        splats: None,
        splat_gpu: None,
        sun: [
            scene.sun.to_light.x as f32,
            scene.sun.to_light.y as f32,
            scene.sun.to_light.z as f32,
            scene.sun.energy,
        ],
        // Light groups: pack_scene authors no tags, so
        // both lights land in the default group and the
        // frame renders display-transformed, exactly as
        // before the extension existed.
        sun_group: crate::lightgroups::DEFAULT_GROUP,
        fill: [
            scene.fill.to_light.x as f32,
            scene.fill.to_light.y as f32,
            scene.fill.to_light.z as f32,
            scene.fill.energy,
        ],
        fill_group: crate::lightgroups::DEFAULT_GROUP,
        // Reception likewise: pack_scene authors no
        // masks, so every class receives every group.
        reception: crate::lightgroups::RECEPTION_RECEIVE_ALL,
        world: [scene.world[0], scene.world[1], scene.world[2], 1.0],
        output_mode: OutputMode::Display,
        camera_pos: [
            camera_pos.x as f32,
            camera_pos.y as f32,
            camera_pos.z as f32,
            1.0,
        ],
        clear_rgba: [clear[0], clear[1], clear[2], 1.0],
        joint_count: model.skin.joints.len(),
    }
}

/// Build the jiggle packet for a model from a
/// `torogao-jiggle/1` set: per-mesh region weights by
/// the one convention in `crate::jiggle::region_weights`.
/// Refuses by name when the set is invalid, empty, or
/// past the GPU application's region bound
/// (`crate::jiggle::GPU_MAX_REGIONS` — the CPU path is
/// unbounded, the dispatched shader consumes vec4
/// weights).
pub fn pack_jiggle(model: &Model, set: &JiggleSet) -> Result<PackedJiggle, RenderError> {
    set.validate()
        .map_err(|e| RenderError::Backend(e.to_string()))?;
    if set.regions.is_empty() {
        return Err(RenderError::Backend(
            "jiggle: the set carries no regions".to_string(),
        ));
    }
    if set.regions.len() > crate::jiggle::GPU_MAX_REGIONS {
        return Err(RenderError::Backend(format!(
            "jiggle: {} regions exceeds the GPU application's bound of {}",
            set.regions.len(),
            crate::jiggle::GPU_MAX_REGIONS
        )));
    }
    let joint_bone_names: Vec<String> = model
        .skin
        .joints
        .iter()
        .map(|&node| model.nodes[node].name.clone())
        .collect();
    let mesh_weights = model
        .meshes
        .iter()
        .map(|mesh| {
            crate::jiggle::region_weights(set, &joint_bone_names, &mesh.joints, &mesh.weights)
                .iter()
                .map(|ws| {
                    let mut row = [0.0_f32; 4];
                    for (slot, w) in ws.iter().enumerate() {
                        row[slot] = *w;
                    }
                    row
                })
                .collect()
        })
        .collect();
    Ok(PackedJiggle {
        region_count: set.regions.len(),
        mesh_weights,
    })
}

/// Directional-light view-projection for the shadow pass:
/// an orthographic frustum fitted to the arc set
/// (half-extent 2.6 m around (0, 0.85, 0)) — a backend
/// concern, but the fitting constants live here so every
/// backend shares them.
pub fn light_view_proj(sun_to_light: V3) -> Mat4 {
    let centre = V3::new(0.0, 0.85, 0.0);
    let eye = centre.plus(sun_to_light.scale(6.0));
    let up = if sun_to_light.y.abs() > 0.9 {
        V3::new(1.0, 0.0, 0.0)
    } else {
        V3::new(0.0, 1.0, 0.0)
    };
    let forward = centre.minus(eye).normalized();
    let right = V3::new(
        forward.y * up.z - forward.z * up.y,
        forward.z * up.x - forward.x * up.z,
        forward.x * up.y - forward.y * up.x,
    )
    .normalized();
    let true_up = V3::new(
        right.y * forward.z - right.z * forward.y,
        right.z * forward.x - right.x * forward.z,
        right.x * forward.y - right.y * forward.x,
    );
    let view = Mat4::from_rows([
        [right.x, right.y, right.z, -right.dot(eye)],
        [true_up.x, true_up.y, true_up.z, -true_up.dot(eye)],
        [-forward.x, -forward.y, -forward.z, forward.dot(eye)],
        [0.0, 0.0, 0.0, 1.0],
    ]);
    let (extent, near, far) = (2.6_f64, 1.0_f64, 12.0_f64);
    let mut ortho = [0.0_f64; 16];
    ortho[0] = 1.0 / extent;
    ortho[5] = 1.0 / extent;
    ortho[10] = 1.0 / (near - far);
    ortho[14] = near / (near - far);
    ortho[15] = 1.0;
    Mat4 { m: ortho }.multiply(view)
}
