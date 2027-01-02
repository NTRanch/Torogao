//! The Vulkan backend (D-1217): ash, headless, one
//! graphics+compute queue, offscreen colour+depth targets,
//! a sun shadow map, and frame readback. Everything Vulkan
//! is in this file; the rest of the crate never names an
//! ash type.
//!
//! Choices, with reasons (rung report carries these):
//! - **Memory: hand-rolled dedicated allocations.** The
//!   allocation pattern is small and static (a few dozen
//!   buffers/images, ~15 MB), so each resource gets its own
//!   `VkDeviceMemory`. Suballocation (gpu-allocator) would
//!   add a dependency with its own ash-version coupling to
//!   save memory this rung does not need to save; it
//!   becomes interesting when the cast/scene count grows,
//!   and the allocator seam is this file's `create_buffer`
//!   / `create_image` pair.
//! - **Synchronisation: one queue, fence per submission,
//!   wait-idle discipline.** The proof is offline and
//!   deterministic; throughput tricks (pipelining, timeline
//!   semaphores) buy nothing and cost auditability.
//! - **Dynamic buffers are host-visible + host-coherent**
//!   and rewritten between submissions, so no flush or
//!   race reasoning is needed under wait-idle.
//! - **Shadow sampling is a manual 3x3 compare**, not a
//!   comparison sampler: hardware PCF behaviour varies
//!   across vendors, and R6 wants the frame to be a
//!   function of the inputs on a fixed adapter.
//! - **No MSAA, no validation layers in evidence runs**
//!   (validation is available via RENDER3D_VALIDATION=1
//!   for smoke runs). EEVEE's plates carry temporal
//!   antialiasing; the single-sample edge delta is a named
//!   rung-1 residual measured by the comparison.

use std::ffi::CStr;

use ash::vk;
use bytemuck::{Pod, Zeroable};

use super::{
    DrawFrame, OutputMode, PackedScene, RenderBackend, RenderedFrame, SkinnedMesh, light_view_proj,
    piece_draw_data,
};
use crate::error::RenderError;
use crate::math::V3;

/// Whether a physical device can serve the contact-AO
/// pass (B1): the ray-query extension set present and
/// the acceleration-structure / ray-query /
/// buffer-device-address features all offered.
fn device_supports_ray_query(instance: &ash::Instance, physical: vk::PhysicalDevice) -> bool {
    // SAFETY: extension enumeration and feature queries
    // on a live physical device handle.
    unsafe {
        let Ok(exts) = instance.enumerate_device_extension_properties(physical) else {
            return false;
        };
        let has = |want: &CStr| {
            exts.iter()
                .any(|e| CStr::from_ptr(e.extension_name.as_ptr()) == want)
        };
        if !has(ash::khr::acceleration_structure::NAME)
            || !has(ash::khr::ray_query::NAME)
            || !has(ash::khr::deferred_host_operations::NAME)
        {
            return false;
        }
        let mut as_features = vk::PhysicalDeviceAccelerationStructureFeaturesKHR::default();
        let mut rq_features = vk::PhysicalDeviceRayQueryFeaturesKHR::default();
        let mut v12_features = vk::PhysicalDeviceVulkan12Features::default();
        let mut features = vk::PhysicalDeviceFeatures2::default()
            .push_next(&mut as_features)
            .push_next(&mut rq_features)
            .push_next(&mut v12_features);
        instance.get_physical_device_features2(physical, &mut features);
        as_features.acceleration_structure == vk::TRUE
            && rq_features.ray_query == vk::TRUE
            && v12_features.buffer_device_address == vk::TRUE
    }
}

fn be(detail: impl Into<String>) -> RenderError {
    RenderError::Backend(detail.into())
}

fn vk_err(context: &str) -> impl Fn(vk::Result) -> RenderError + '_ {
    move |result| be(format!("{context}: {result:?}"))
}

const SHADOW_SIZE: u32 = 2048;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    view_proj: [f32; 16],
    light_view_proj: [f32; 16],
    sun: [f32; 4],
    fill: [f32; 4],
    world: [f32; 4],
    camera_pos: [f32; 4],
    // Toon extension (gap G1). The GLSL block in the
    // character/outline shaders declares these fields;
    // shaders predating the extension (set, depth)
    // declare only the prefix above, which stays legal
    // because the bound range covers the full block.
    view: [f32; 16],
    /// x: toon enabled, y: warm_cool, z: outline width
    /// (m), w: rim strength.
    toon0: [f32; 4],
    /// x: head joint index (-1 = face branch off),
    /// y: SDF softness, z: Family B albedo-texture flag
    /// (1 = the scene carries a shared base-colour
    /// texture), w: output mode (0 = display transform,
    /// 1 = linear light-group contribution pass).
    toon1: [f32; 4],
    head_forward: [f32; 4],
    head_right: [f32; 4],
    // Light-group reception (v2). Appended after the
    // v1 block: shaders declaring only the prefix (set,
    // depth, outline) stay legal, as with the toon
    // extension above. Four classes per vec4, one u32
    // per class holding its 16-bit reception mask.
    reception: [[u32; 4]; 4],
    /// x: the sun's light group, y: the fill's (the
    /// ambient group is 0 by definition). Carried as
    /// data beside the energies; the backend performs
    /// no selection with them.
    light_groups: [f32; 4],
    // Gap-fix extension (2026-11-26): appended after the
    // v2 reception fields at the gapfix landing
    // (composition order ruled 2026-11-30: main's fields
    // first, mirroring the character shader's block).
    /// xyz: shadow tint colour, w: factor (GAP-6).
    toon2: [f32; 4],
    /// x: exposure, y: world saturation, z: world
    /// value, w: value enhance (GAP-7).
    toon3: [f32; 4],
    /// xyz: blush colour, w: blush strength (GAP-9).
    toon4: [f32; 4],
    /// xyz: lip colour, w: lip strength (GAP-9).
    toon5: [f32; 4],
    /// x: nose strength (GAP-9), y: band frequency,
    /// z: band mix, w: band offset (GAP-4).
    toon6: [f32; 4],
    /// x: band window lo, y: band window hi, z: band
    /// view dependence (GAP-4), w: reserved.
    toon7: [f32; 4],
    // Skin extension (V1), appended after the gap-fix
    // fields, identically in character.frag; the layout
    // table lives in crate::skin (SkinSettings::
    // uniforms), from which these are filled.
    /// x: enabled, y: arousal, z: wetness, w: SSS wrap.
    skin0: [f32; 4],
    /// x: transmission strength, y: distortion,
    /// z: power, w: thickness constant.
    skin1: [f32; 4],
    /// xyz: transmission tint, w: thickness source
    /// (0 constant, 1 map).
    skin2: [f32; 4],
    /// x: flush strength, y: flush body weight,
    /// z: flush specular scale, w: wet specular boost.
    skin3: [f32; 4],
    /// xyz: flush colour, w: wet darken.
    skin4: [f32; 4],
    /// xyz: drip direction, w: drip strength.
    skin5: [f32; 4],
    // Surface states (V2, 2026-12-01): appended after
    // the V1 skin extension, mirroring the character
    // shader's block; prefix-declaring shaders stay
    // legal, as with every extension above.
    /// x: wetness, y: wet waterline (world Y, m),
    /// z: wet band softness (m), w: wet transmission.
    surf0: [f32; 4],
    /// x: goosebumps amount, y: goosebumps scale
    /// (cells/m), z: aniso strength, w: aniso shift.
    surf1: [f32; 4],
    /// xyz: emissive colour, w: emissive intensity.
    surf2: [f32; 4],
    /// x: pulse amplitude, y: pulse frequency (Hz),
    /// z: pulse phase (cycles), w: emissive ID (-1 =
    /// none).
    surf3: [f32; 4],
    /// x: scene time (s), y: aniso exponent scale,
    /// z: wet spec exponent scale, w: reserved.
    surf4: [f32; 4],
    // Contact-AO extension (B1, 2026-12-01): appended
    // after the V2 surface fields, identically in
    // character.frag; the layout table lives in
    // crate::contactao (AoSettings::uniforms), from
    // which this is filled.
    /// x: enabled (0/1), y: strength, z: radius (m),
    /// w: bias (m).
    ao0: [f32; 4],
    // C-3 bake-set extension, appended after the
    // light-group block: x: bake-set gate (1 = the scene
    // carries a resolved bake-set; 0 = the bake samplers
    // hold the spec defaults and no bake term runs, so
    // pre-C-3 frames stay bit-identical).
    bake0: [f32; 4],
    // Local-light extension (scene-3d/1 Phase 1),
    // appended after the C-3 bake fields, identically in
    // character.frag and set.frag; prefix-declaring
    // shaders stay legal, as with every extension above.
    // Layout table (one row per local light, bound
    // MAX_LOCAL_LIGHTS = 16):
    /// xyz: world position, w: range (m).
    local_pos: [[f32; 4]; 16],
    /// rgb: colour, w: energy.
    local_col: [[f32; 4]; 16],
    /// xyz: spot travel direction (unit), w: cos(outer).
    local_dir: [[f32; 4]; 16],
    /// x: cos(inner), y: kind (0 point, 1 spot),
    /// z: light group, w: reserved.
    local_misc: [[f32; 4]; 16],
    /// x: live local-light count, yzw: reserved.
    local_meta: [f32; 4],
    // Cel extension (SK-0702 law, 2026-12-24), appended
    // after the local-light fields, identically in
    // character.frag and outline.vert; the layout
    // table lives in crate::cel (CelSpec::uniforms),
    // from which these are filled.
    /// x: enabled, y: gain, z: steps, w: spec threshold.
    cel0: [f32; 4],
    /// xyz: thresholds t1..t3, w: outline ink factor.
    cel1: [f32; 4],
    /// xyz: ratios mid/shadow/deep, w: hue shift (deg).
    cel2: [f32; 4],
    /// xyz: outline ink colour (linear), w: reserved.
    cel3: [f32; 4],
    // Jiggle extension (V3): appended after the cel
    // fields, identically in character.frag and
    // character.vert; prefix-declaring shaders stay
    // legal, as with every extension above.
    /// x: stage active (0/1) — the character vertex
    /// stage reads the jiggle dispatch's displaced
    /// positions (binding 39) instead of its own skinned
    /// positions; yzw: reserved.
    jiggle0: [f32; 4],
    // Toon-layer rung 1 extension (2026-11-27): appended
    // after the gap-fix fields, mirroring the character
    // shader's block.
    /// x: eye specular scale, y: tear glint strength,
    /// z: body-skin flush strength, w: skin specular
    /// scale (expression system, brief section 3.2).
    toon8: [f32; 4],
    /// x: blush spread, yzw: flush colour
    /// (expression system, brief section 3.2).
    toon9: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct CharPush {
    base_color: [f32; 4],
    roughness: f32,
    metallic: f32,
    /// Alpha-overlay flag for the fragment stage
    /// (1.0 = the mesh's material is blend class), at
    /// push-block offset 24 in the shaders' Push block.
    overlay: f32,
    _pad: f32,
}

/// Push block of `jiggle.comp` (paramblocks.json,
/// program jiggle.comp): vertex count + region count.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct JigglePush {
    vertex_count: u32,
    region_count: u32,
}

/// Draw-data entry for one set piece (std430 layout of the
/// shader's `PieceDraw`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct PieceDrawRaw {
    model: [f32; 16],
    normal_cols: [[f32; 4]; 3],
    albedo_rough: [f32; 4],
    emission: [f32; 4],
    /// Toon-contract constants (env-set/1), appended last
    /// so prefix-declaring shaders (setdepth) stay valid:
    /// x = material ID or -1 (legacy), y = AO, z = spec,
    /// w = metal.
    toon: [f32; 4],
    /// Outline constants (P4), appended after `toon`:
    /// xyz = ink colour (linear), w = width in metres
    /// (0 = the piece draws no hull).
    outline: [f32; 4],
}

struct Buffer {
    handle: vk::Buffer,
    memory: vk::DeviceMemory,
    size: u64,
    mapped: Option<*mut u8>,
}

impl Buffer {
    fn destroy(&self, device: &ash::Device) {
        // SAFETY: the handle was created by this device and
        // is destroyed exactly once, at backend teardown,
        // after the queue has gone idle.
        unsafe {
            if self.mapped.is_some() {
                device.unmap_memory(self.memory);
            }
            device.destroy_buffer(self.handle, None);
            device.free_memory(self.memory, None);
        }
    }

    /// Write POD data into a persistently mapped buffer.
    fn write<T: Pod>(&self, data: &[T]) {
        let bytes = bytemuck::cast_slice(data);
        assert!(bytes.len() as u64 <= self.size, "buffer write overflow");
        // SAFETY: the buffer is host-visible and persistently
        // mapped for its lifetime; callers write only between
        // submissions (wait-idle discipline), so no GPU work
        // can be reading it concurrently.
        unsafe {
            let dst = self.mapped.expect("buffer not mapped");
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
        }
    }
}

struct ImageRes {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
}

impl ImageRes {
    fn destroy(&self, device: &ash::Device) {
        // SAFETY: as with Buffer::destroy — unique handles,
        // torn down once, queue idle.
        unsafe {
            device.destroy_image_view(self.view, None);
            device.destroy_image(self.image, None);
            device.free_memory(self.memory, None);
        }
    }
}

struct MeshGpu {
    set: vk::DescriptorSet,
    compute_set: vk::DescriptorSet,
    index_buffer: Buffer,
    index_count: u32,
    vertex_count: u32,
    /// Static SSBOs (device-local), kept for teardown.
    statics: Vec<Buffer>,
    out_positions: Buffer,
    out_normals: Buffer,
    stage_positions: Buffer,
    stage_normals: Buffer,
    /// Contact AO (B1): per-vertex occlusion, written
    /// by the ray-query pass, read at binding 26 by
    /// the character vertex shader. Always allocated
    /// and zero-filled (the neutral state); the pass
    /// runs only when the scene's AO block is enabled.
    occlusion: Buffer,
    /// Contact AO (B1): acceleration-structure-owned
    /// copies of the posed positions (refreshed per AO
    /// frame from `out_positions`) and of the index
    /// buffer (static), created only on ray-query
    /// devices — the scene's own buffers lack the AS
    /// usage flags, and existing buffer creation is
    /// not touched.
    ao_positions: Option<Buffer>,
    ao_indices: Option<Buffer>,
    /// Jiggle stage (V3): the mesh's region-weights SSBO
    /// (jiggle set binding 1) and its descriptor set.
    /// Both exist only when the packed scene carries
    /// jiggle data.
    jiggle_weights: Option<Buffer>,
    jiggle_set: Option<vk::DescriptorSet>,
    /// Jiggle stage (V3): the displaced positions the
    /// jiggle dispatch writes (jiggle set binding 3),
    /// read by the character vertex stage at char
    /// binding 39. Always allocated (a dummy when the
    /// scene carries no jiggle data — the stage flag
    /// is 0 then and the buffer is never read).
    jiggle_out: Buffer,
}

struct PieceGpu {
    vertex_buffer: Buffer,
    index_buffer: Buffer,
    index_count: u32,
    /// Contact AO (B1): AS-owned copies of the piece's
    /// interleaved vertex buffer and index buffer
    /// (static geometry; the piece's model matrix is
    /// the TLAS instance transform). Ray-query devices
    /// only, as with the mesh copies.
    ao_vertex: Option<Buffer>,
    ao_index: Option<Buffer>,
}

/// A packed splat layer's GPU side: the projected,
/// sorted quad stream (DESIGN.md §3), drawn in one
/// indexed call.
struct SplatGpu {
    vertex_buffer: Buffer,
    index_buffer: Buffer,
    index_count: u32,
}

/// Push constants of `shaders/splat_project.comp`.
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct SplatProjectPush {
    splat_count: u32,
    frame_base: u32,
}

/// Push constants of the radix pass shaders (the scan
/// reads only `num_blocks`, at the same offset).
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct SplatSortPush {
    splat_count: u32,
    word: u32,
    shift: u32,
    num_blocks: u32,
}

/// Push constants of `shaders/splat_gather.comp`.
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct SplatGatherPush {
    splat_count: u32,
    width: u32,
    height: u32,
}

/// A GPU-path splat layer's device state (DESIGN.md
/// §6.1): the resident records, the projection/sort
/// scratch, the quad stream the splat graphics
/// pipeline draws, and the host-side layer state the
/// parameter block is rebuilt from.
struct SplatGpuState {
    /// The camera the layer was compiled for.
    camera: crate::splat_gpu::SplatCamera,
    /// Scene world colour (the light response's tint).
    world: [f32; 3],
    /// The layer's light response, when named.
    response: Option<crate::splat_light::LightResponse>,
    /// The layer's shadow map, retained for parameter
    /// rebuilds (its depths also live in the texture).
    shadow_map: Option<crate::splat_light::SplatShadowMap>,
    /// The layer's current transform.
    transform: crate::splat::SplatTransform,
    /// Splat count of each resident frame.
    frame_counts: Vec<u32>,
    /// Record offset of each resident frame.
    frame_offsets: Vec<u32>,
    /// The frame the next dispatch projects.
    current_frame: usize,
    /// Radix blocks at the largest frame's count.
    num_blocks: u32,
    records: Buffer,
    projected: Buffer,
    keys: [Buffer; 2],
    block_hist: Buffer,
    block_offsets: Buffer,
    bin_totals: Buffer,
    counter: Buffer,
    vertices: Buffer,
    indices: Buffer,
    indirect: Buffer,
    params: Buffer,
    shadow_image: ImageRes,
    shadow_sampler: vk::Sampler,
    pool: vk::DescriptorPool,
    project_layout: vk::DescriptorSetLayout,
    sort_layout: vk::DescriptorSetLayout,
    gather_layout: vk::DescriptorSetLayout,
    project_pipeline_layout: vk::PipelineLayout,
    sort_pipeline_layout: vk::PipelineLayout,
    gather_pipeline_layout: vk::PipelineLayout,
    project_pipeline: vk::Pipeline,
    hist_pipeline: vk::Pipeline,
    scan_pipeline: vk::Pipeline,
    scatter_pipeline: vk::Pipeline,
    gather_pipeline: vk::Pipeline,
    project_set: vk::DescriptorSet,
    sort_sets: [vk::DescriptorSet; 2],
    gather_set: vk::DescriptorSet,
    snap_projected: Buffer,
    snap_keys: Buffer,
    snap_counter: Buffer,
    snap_vertices: Buffer,
    snap_indirect: Buffer,
}

struct SceneGpu {
    colour: ImageRes,
    depth: ImageRes,
    shadow: ImageRes,
    shadow_sampler: vk::Sampler,
    render_pass: vk::RenderPass,
    shadow_pass: vk::RenderPass,
    framebuffer: vk::Framebuffer,
    shadow_framebuffer: vk::Framebuffer,
    char_layout: vk::DescriptorSetLayout,
    set_layout: vk::DescriptorSetLayout,
    compute_layout: vk::DescriptorSetLayout,
    pool: vk::DescriptorPool,
    char_pipeline: vk::Pipeline,
    char_depth_pipeline: vk::Pipeline,
    /// The alpha-overlay pipeline: character shaders
    /// with fixed-function blending and no depth write.
    film_pipeline: vk::Pipeline,
    outline_pipeline: vk::Pipeline,
    /// The set-piece inverted-hull pipeline (P4):
    /// setoutline.vert + the character hull's fragment
    /// shader, front-face culled, no depth write.
    set_outline_pipeline: vk::Pipeline,
    set_pipeline: vk::Pipeline,
    set_depth_pipeline: vk::Pipeline,
    compute_pipeline: vk::Pipeline,
    /// The splat pipeline: projected Gaussian quads,
    /// film's "over" blend, depth test on, depth write
    /// off. Drawn between the opaque block and the
    /// film overlay (DESIGN.md §1). Always created;
    /// with no splat layer it simply never draws.
    splat_pipeline: vk::Pipeline,
    splat_pipeline_layout: vk::PipelineLayout,
    /// The scene's splat layer, when it carries one.
    splats: Option<SplatGpu>,
    /// The scene's GPU-path splat layer (DESIGN.md
    /// §6.1), when it carries one: projected and
    /// sorted on-device each frame.
    splats_gpu: Option<SplatGpuState>,
    /// Toon contract textures (packed, ramp, face SDF,
    /// sphere) — the scene's own, or 1x1 dummies when the
    /// scene carries no toon data (descriptors must stay
    /// valid; the shader branch is off then).
    toon_images: Vec<ImageRes>,
    /// The Family B albedo textures (one per slot).
    albedo_images: Vec<ImageRes>,
    /// The C-3 bake-set textures (eleven, in BakeSlot
    /// order): the scene's resolved set, or the spec's
    /// 1x1 defaults when the scene carries none (the
    /// descriptors must stay valid; the bake gate is off
    /// then and nothing samples them).
    bake_images: Vec<ImageRes>,
    /// White 1x1 bound for untextured materials.
    albedo_dummy: ImageRes,
    toon_linear_sampler: vk::Sampler,
    toon_nearest_sampler: vk::Sampler,
    /// Whether the outline pass draws (toon data present
    /// and a positive outline width).
    outline_enabled: bool,
    /// Per-mesh alpha-overlay partition (packed-mesh
    /// order): true routes the mesh to the film pass
    /// instead of the opaque character pass.
    mesh_overlay: Vec<bool>,
    char_pipeline_layout: vk::PipelineLayout,
    set_pipeline_layout: vk::PipelineLayout,
    compute_pipeline_layout: vk::PipelineLayout,
    uniforms: Buffer,
    joints: Buffer,
    weight_buffers: Vec<Buffer>,
    draw_data: Buffer,
    readback: Buffer,
    meshes: Vec<MeshGpu>,
    mesh_pushes: Vec<CharPush>,
    pieces: Vec<PieceGpu>,
    /// Packed pieces, kept for per-frame draw data and
    /// visibility (the Toy's material + every window).
    piece_meta: Vec<super::PackedSetPiece>,
    /// The scene's contact-AO parameter block
    /// (`crate::contactao`), retained from the packed
    /// scene at upload as `piece_meta` is retained for
    /// per-frame draw data: `render_frame` reads it to
    /// decide and prepare the AO pass.
    ao: crate::contactao::AoSettings,
    /// Jiggle stage (V3): the dispatch's layout, pipeline
    /// and layout, the shared per-frame region-offsets
    /// buffer (host-visible, GPU_MAX_REGIONS vec4s), and
    /// the packed region count (0 = the stage is not
    /// packed; a frame carrying offsets then refuses by
    /// name in `render_frame`).
    jiggle_layout: vk::DescriptorSetLayout,
    jiggle_pipeline: vk::Pipeline,
    jiggle_pipeline_layout: vk::PipelineLayout,
    jiggle_offsets: Buffer,
    jiggle_regions: usize,
    set_set: vk::DescriptorSet,
    width: u32,
    height: u32,
    clear: [f32; 4],
}

/// The Vulkan backend. Owns the instance/device and, once
/// `upload_scene` has run, the scene's GPU resources.
pub struct VulkanBackend {
    _entry: ash::Entry,
    instance: ash::Instance,
    physical: vk::PhysicalDevice,
    device: ash::Device,
    queue: vk::Queue,
    mem_props: vk::PhysicalDeviceMemoryProperties,
    description: String,
    /// Whether the picked device exposes shaderFloat64
    /// (the GPU splat path's hard requirement; the
    /// projection arithmetic is fp64, DESIGN.md §6.1).
    shader_float64: bool,
    cmd_pool: vk::CommandPool,
    cmd: vk::CommandBuffer,
    fence: vk::Fence,
    scene: Option<SceneGpu>,
    /// Whether the chosen device exposed the ray-query
    /// extension set at creation (and the device was
    /// created with it). AO entry points refuse by
    /// name when this is false.
    rt_supported: bool,
    /// The contact-AO engine (B1), created lazily on
    /// the first AO call so non-AO backends never pay
    /// for it.
    ao_engine: Option<AoEngine>,
}

impl VulkanBackend {
    /// Create the instance and pick a device: the A6000
    /// first (estate heavy-compute policy), then any
    /// discrete GPU, then any device with a
    /// graphics+compute queue.
    pub fn new() -> Result<VulkanBackend, RenderError> {
        Self::create(None)
    }

    /// Create on the first device whose name contains
    /// `device_substr` (the AO trial's cross-adapter
    /// run names the 4070 this way; the default policy
    /// would always pick the A6000). Refuses by name
    /// when no device matches.
    pub fn new_on(device_substr: &str) -> Result<VulkanBackend, RenderError> {
        Self::create(Some(device_substr))
    }

    fn create(want_device: Option<&str>) -> Result<VulkanBackend, RenderError> {
        // SAFETY: ash entry points are loaded from the
        // system Vulkan loader; every call below checks its
        // Result, and handles are owned by this struct and
        // destroyed in Drop.
        let entry = unsafe { ash::Entry::load() }.map_err(|e| be(format!("vulkan loader: {e}")))?;
        let app_info = vk::ApplicationInfo::default()
            .application_name(c"torogao-render3d")
            .api_version(vk::API_VERSION_1_2);
        let mut layers: Vec<*const i8> = Vec::new();
        let validation = std::env::var_os("RENDER3D_VALIDATION").is_some();
        if validation {
            layers.push(c"VK_LAYER_KHRONOS_validation".as_ptr());
        }
        let instance = unsafe {
            entry.create_instance(
                &vk::InstanceCreateInfo::default()
                    .application_info(&app_info)
                    .enabled_layer_names(&layers),
                None,
            )
        }
        .map_err(vk_err("create_instance"))?;

        let devices = unsafe { instance.enumerate_physical_devices() }
            .map_err(vk_err("enumerate_physical_devices"))?;
        let mut best: Option<(i32, vk::PhysicalDevice, u32, String)> = None;
        for pd in devices {
            let props = unsafe { instance.get_physical_device_properties(pd) };
            let name = unsafe { CStr::from_ptr(props.device_name.as_ptr()) }
                .to_string_lossy()
                .into_owned();
            let families = unsafe { instance.get_physical_device_queue_family_properties(pd) };
            let queue_family = families.iter().position(|f| {
                f.queue_flags
                    .contains(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE)
            });
            let Some(queue_family) = queue_family else {
                continue;
            };
            if let Some(want) = want_device {
                // Named-device selection: the first
                // match wins; scoring does not apply.
                if name.contains(want) && best.is_none() {
                    best = Some((0, pd, queue_family as u32, name));
                }
                continue;
            }
            let mut score = 0;
            if props.device_type == vk::PhysicalDeviceType::DISCRETE_GPU {
                score += 10;
            }
            if name.contains("A6000") {
                score += 100;
            } else if name.contains("NVIDIA") {
                score += 5;
            }
            if best.as_ref().is_none_or(|(s, _, _, _)| score > *s) {
                best = Some((score, pd, queue_family as u32, name));
            }
        }
        let Some((_, physical, queue_family, device_name)) = best else {
            // SAFETY: instance teardown on the error path.
            unsafe { instance.destroy_instance(None) };
            return Err(be(match want_device {
                Some(want) => format!(
                    "no Vulkan device matching '{want}' with a \
                     graphics+compute queue was found"
                ),
                None => "no Vulkan device with a graphics+compute queue was found".to_string(),
            }));
        };
        let props = unsafe { instance.get_physical_device_properties(physical) };
        let driver = props.driver_version;
        // Vulkan version bit layout: major << 22 |
        // minor << 12 | patch.
        let api = props.api_version;
        let description = format!(
            "{device_name} (Vulkan {}.{}.{}, driver raw {driver})",
            api >> 22,
            (api >> 12) & 0x3ff,
            api & 0xfff,
        );
        // Ray-query support (review item B1): the
        // extension set plus the feature chain,
        // detected on the chosen device, never assumed.
        // A device without it still serves every pre-B1
        // path; the AO entry points refuse by name
        // there.
        let rt_supported = device_supports_ray_query(&instance, physical);
        let description = if rt_supported {
            format!("{description} + ray query")
        } else {
            description
        };
        // The GPU splat path (DESIGN.md §6.1) projects
        // in fp64: enable shaderFloat64 when the picked
        // device exposes it, and let the splat upload
        // refuse the layer when it does not.
        let device_features = unsafe { instance.get_physical_device_features(physical) };
        let shader_float64 = device_features.shader_float64 == vk::TRUE;
        let enabled_features = vk::PhysicalDeviceFeatures::default().shader_float64(shader_float64);
        let queue_info = vk::DeviceQueueCreateInfo::default()
            .queue_family_index(queue_family)
            .queue_priorities(&[1.0]);
        let device = unsafe {
            if rt_supported {
                let ext_names = [
                    ash::khr::acceleration_structure::NAME.as_ptr(),
                    ash::khr::ray_query::NAME.as_ptr(),
                    ash::khr::deferred_host_operations::NAME.as_ptr(),
                ];
                let mut v12_features =
                    vk::PhysicalDeviceVulkan12Features::default().buffer_device_address(true);
                let mut as_features = vk::PhysicalDeviceAccelerationStructureFeaturesKHR::default()
                    .acceleration_structure(true);
                let mut rq_features =
                    vk::PhysicalDeviceRayQueryFeaturesKHR::default().ray_query(true);
                instance.create_device(
                    physical,
                    &vk::DeviceCreateInfo::default()
                        .queue_create_infos(&[queue_info])
                        .enabled_features(&enabled_features)
                        .enabled_extension_names(&ext_names)
                        .push_next(&mut v12_features)
                        .push_next(&mut as_features)
                        .push_next(&mut rq_features),
                    None,
                )
            } else {
                instance.create_device(
                    physical,
                    &vk::DeviceCreateInfo::default()
                        .queue_create_infos(&[queue_info])
                        .enabled_features(&enabled_features),
                    None,
                )
            }
        }
        .map_err(vk_err("create_device"))?;
        let queue = unsafe { device.get_device_queue(queue_family, 0) };
        let mem_props = unsafe { instance.get_physical_device_memory_properties(physical) };
        let cmd_pool = unsafe {
            device.create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(queue_family)
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )
        }
        .map_err(vk_err("create_command_pool"))?;
        let cmd = unsafe {
            device.allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(cmd_pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(1),
            )
        }
        .map_err(vk_err("allocate_command_buffers"))?[0];
        let fence = unsafe { device.create_fence(&vk::FenceCreateInfo::default(), None) }
            .map_err(vk_err("create_fence"))?;
        Ok(VulkanBackend {
            _entry: entry,
            instance,
            physical,
            device,
            queue,
            mem_props,
            description,
            shader_float64,
            cmd_pool,
            cmd,
            fence,
            scene: None,
            rt_supported,
            ao_engine: None,
        })
    }

    fn find_memory_type(
        &self,
        type_bits: u32,
        flags: vk::MemoryPropertyFlags,
    ) -> Result<u32, RenderError> {
        for i in 0..self.mem_props.memory_type_count {
            let ty = self.mem_props.memory_types[i as usize];
            if type_bits & (1 << i) != 0 && ty.property_flags.contains(flags) {
                return Ok(i);
            }
        }
        Err(be(format!("no memory type for {flags:?}")))
    }

    fn create_buffer(
        &self,
        size: u64,
        usage: vk::BufferUsageFlags,
        flags: vk::MemoryPropertyFlags,
        mapped: bool,
    ) -> Result<Buffer, RenderError> {
        assert!(size > 0, "zero-size buffer requested");
        // SAFETY: device calls with checked results; the
        // returned handles are uniquely owned by the Buffer.
        unsafe {
            let handle = self
                .device
                .create_buffer(
                    &vk::BufferCreateInfo::default().size(size).usage(usage),
                    None,
                )
                .map_err(vk_err("create_buffer"))?;
            let req = self.device.get_buffer_memory_requirements(handle);
            let memory_type = self.find_memory_type(req.memory_type_bits, flags)?;
            let memory = self
                .device
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(req.size)
                        .memory_type_index(memory_type),
                    None,
                )
                .map_err(vk_err("allocate_memory"))?;
            self.device
                .bind_buffer_memory(handle, memory, 0)
                .map_err(vk_err("bind_buffer_memory"))?;
            let mapped_ptr = if mapped {
                let ptr = self
                    .device
                    .map_memory(memory, 0, size, vk::MemoryMapFlags::empty())
                    .map_err(vk_err("map_memory"))?;
                Some(ptr as *mut u8)
            } else {
                None
            };
            Ok(Buffer {
                handle,
                memory,
                size,
                mapped: mapped_ptr,
            })
        }
    }

    fn create_image(
        &self,
        width: u32,
        height: u32,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
        aspect: vk::ImageAspectFlags,
    ) -> Result<ImageRes, RenderError> {
        // SAFETY: as with create_buffer; the ImageRes owns
        // image + memory + view uniquely.
        unsafe {
            let image = self
                .device
                .create_image(
                    &vk::ImageCreateInfo::default()
                        .image_type(vk::ImageType::TYPE_2D)
                        .format(format)
                        .extent(vk::Extent3D {
                            width,
                            height,
                            depth: 1,
                        })
                        .mip_levels(1)
                        .array_layers(1)
                        .samples(vk::SampleCountFlags::TYPE_1)
                        .tiling(vk::ImageTiling::OPTIMAL)
                        .usage(usage)
                        .initial_layout(vk::ImageLayout::UNDEFINED),
                    None,
                )
                .map_err(vk_err("create_image"))?;
            let req = self.device.get_image_memory_requirements(image);
            let memory_type =
                self.find_memory_type(req.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL)?;
            let memory = self
                .device
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(req.size)
                        .memory_type_index(memory_type),
                    None,
                )
                .map_err(vk_err("allocate_memory(image)"))?;
            self.device
                .bind_image_memory(image, memory, 0)
                .map_err(vk_err("bind_image_memory"))?;
            let view = self
                .device
                .create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(image)
                        .view_type(vk::ImageViewType::TYPE_2D)
                        .format(format)
                        .subresource_range(
                            vk::ImageSubresourceRange::default()
                                .aspect_mask(aspect)
                                .level_count(1)
                                .layer_count(1),
                        ),
                    None,
                )
                .map_err(vk_err("create_image_view"))?;
            Ok(ImageRes {
                image,
                memory,
                view,
            })
        }
    }

    /// Record `record` into the shared command buffer,
    /// submit, and wait for completion.
    fn submit_and_wait(&self, record: impl FnOnce(vk::CommandBuffer)) -> Result<(), RenderError> {
        // SAFETY: the command buffer is used by one
        // submission at a time and always waited on before
        // reuse (wait-idle discipline).
        unsafe {
            self.device
                .reset_command_buffer(self.cmd, vk::CommandBufferResetFlags::empty())
                .map_err(vk_err("reset_command_buffer"))?;
            self.device
                .begin_command_buffer(self.cmd, &vk::CommandBufferBeginInfo::default())
                .map_err(vk_err("begin_command_buffer"))?;
            record(self.cmd);
            self.device
                .end_command_buffer(self.cmd)
                .map_err(vk_err("end_command_buffer"))?;
            self.device
                .reset_fences(&[self.fence])
                .map_err(vk_err("reset_fences"))?;
            self.device
                .queue_submit(
                    self.queue,
                    &[vk::SubmitInfo::default().command_buffers(&[self.cmd])],
                    self.fence,
                )
                .map_err(vk_err("queue_submit"))?;
            self.device
                .wait_for_fences(&[self.fence], true, u64::MAX)
                .map_err(vk_err("wait_for_fences"))?;
        }
        Ok(())
    }

    /// Upload bytes into a fresh device-local buffer.
    fn upload_buffer(
        &self,
        data: &[u8],
        usage: vk::BufferUsageFlags,
    ) -> Result<Buffer, RenderError> {
        let staging = self.create_buffer(
            data.len() as u64,
            vk::BufferUsageFlags::TRANSFER_SRC,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
            true,
        )?;
        // SAFETY: staging is host-visible and mapped; the
        // copy is bounds-checked by the slice lengths.
        unsafe {
            std::ptr::copy_nonoverlapping(
                data.as_ptr(),
                staging.mapped.expect("staging mapped"),
                data.len(),
            );
        }
        let device_buffer = self.create_buffer(
            data.len() as u64,
            usage | vk::BufferUsageFlags::TRANSFER_DST,
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
            false,
        )?;
        let src = staging.handle;
        let dst = device_buffer.handle;
        let len = data.len() as u64;
        // SAFETY: both buffers are live and sized `len`.
        self.submit_and_wait(|cmd| unsafe {
            self.device
                .cmd_copy_buffer(cmd, src, dst, &[vk::BufferCopy::default().size(len)]);
        })?;
        staging.destroy(&self.device);
        Ok(device_buffer)
    }

    /// Upload one texture into a fresh device-local
    /// sampled image. The toon contract textures upload as
    /// R8G8B8A8_UNORM: the authored bytes ARE the shader
    /// values; no sRGB decode — the display transform
    /// happens once, at the end of the fragment shader.
    /// The Family B albedo uploads as R8G8B8A8_SRGB: a
    /// glTF base-colour texture is sRGB-encoded by spec,
    /// and the sampler's decode makes its values linear
    /// like every other albedo input (vertex colour,
    /// material factor), which is also what the Blender
    /// side of the parity pair does with the same file.
    fn upload_image(
        &self,
        tex: &crate::toon::ToonImage,
        format: vk::Format,
    ) -> Result<ImageRes, RenderError> {
        let image = self.create_image(
            tex.width,
            tex.height,
            format,
            vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
        )?;
        let staging = self.create_buffer(
            tex.rgba.len() as u64,
            vk::BufferUsageFlags::TRANSFER_SRC,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
            true,
        )?;
        // SAFETY: staging is host-visible and mapped; the
        // copy length is the texture's byte count, checked
        // against the buffer size by construction.
        unsafe {
            std::ptr::copy_nonoverlapping(
                tex.rgba.as_ptr(),
                staging.mapped.expect("staging mapped"),
                tex.rgba.len(),
            );
        }
        let handle = image.image;
        let (width, height) = (tex.width, tex.height);
        let src = staging.handle;
        // SAFETY: the image and staging buffer are live;
        // the barriers move the image UNDEFINED ->
        // TRANSFER_DST -> SHADER_READ_ONLY around the copy,
        // all inside one waited submission.
        self.submit_and_wait(|cmd| unsafe {
            let to_dst = vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(handle)
                .subresource_range(
                    vk::ImageSubresourceRange::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .level_count(1)
                        .layer_count(1),
                )
                .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE);
            self.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_dst],
            );
            let region = vk::BufferImageCopy::default()
                .image_subresource(
                    vk::ImageSubresourceLayers::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .layer_count(1),
                )
                .image_extent(vk::Extent3D {
                    width,
                    height,
                    depth: 1,
                });
            self.device.cmd_copy_buffer_to_image(
                cmd,
                src,
                handle,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[region],
            );
            let to_read = vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(handle)
                .subresource_range(
                    vk::ImageSubresourceRange::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .level_count(1)
                        .layer_count(1),
                )
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(vk::AccessFlags::SHADER_READ);
            self.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_read],
            );
        })?;
        staging.destroy(&self.device);
        Ok(image)
    }

    fn shader_module(&self, bytes: &[u8]) -> Result<vk::ShaderModule, RenderError> {
        let words = ash::util::read_spv(&mut std::io::Cursor::new(bytes))
            .map_err(|e| be(format!("spv read: {e}")))?;
        // SAFETY: the SPIR-V words come from this crate's
        // build (glslc over in-tree sources).
        unsafe {
            self.device
                .create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None)
        }
        .map_err(vk_err("create_shader_module"))
    }

    /// Build the GPU splat state (DESIGN.md §6.1) for
    /// one uploaded layer: the resident records of
    /// every sequence frame, the projection/sort
    /// scratch, the quad-stream buffers the graphics
    /// splat pipeline draws, the compute pipelines,
    /// and the snapshot staging. Buffers are sized to
    /// the largest frame; per-frame counts ride in
    /// the push constants.
    fn build_splat_gpu(
        &self,
        packet: &crate::splat_gpu::PackedGpuSplats,
        world: [f32; 4],
    ) -> Result<SplatGpuState, RenderError> {
        if !self.shader_float64 {
            return Err(be(
                "the GPU splat path (DESIGN.md §6.1) requires shaderFloat64; \
                 the picked device does not expose it",
            ));
        }
        let device = &self.device;
        let frame_counts: Vec<u32> = packet
            .frames
            .iter()
            .map(|f| f.splats.len() as u32)
            .collect();
        let mut frame_offsets: Vec<u32> = Vec::with_capacity(frame_counts.len());
        let mut total = 0_u32;
        for count in &frame_counts {
            frame_offsets.push(total);
            total += count;
        }
        let max_count = frame_counts.iter().copied().max().unwrap_or(0);
        let num_blocks = max_count.div_ceil(256);
        let projected_size = std::mem::size_of::<crate::splat_gpu::ProjectedRecord>() as u64;
        let vertex_size = std::mem::size_of::<crate::splat::SplatVertex>() as u64;

        // Resident records: every frame concatenated
        // (the resident sequence format of
        // crate::splat_gpu's module docs).
        let mut records: Vec<crate::splat_gpu::GpuSplatRecord> = Vec::with_capacity(total as usize);
        for frame in &packet.frames {
            records.extend(crate::splat_gpu::frame_records(frame));
        }
        let records_buffer = self.upload_buffer(
            bytemuck::cast_slice(&records),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let storage = vk::BufferUsageFlags::STORAGE_BUFFER;
        let device_local = vk::MemoryPropertyFlags::DEVICE_LOCAL;
        let projected_buffer = self.create_buffer(
            u64::from(max_count) * projected_size,
            storage | vk::BufferUsageFlags::TRANSFER_SRC,
            device_local,
            false,
        )?;
        let keys_a = self.create_buffer(
            u64::from(max_count) * 16,
            storage | vk::BufferUsageFlags::TRANSFER_SRC,
            device_local,
            false,
        )?;
        let keys_b = self.create_buffer(u64::from(max_count) * 16, storage, device_local, false)?;
        let hist_buffer = self.create_buffer(
            u64::from(num_blocks) * 256 * 4,
            storage,
            device_local,
            false,
        )?;
        let offsets_buffer = self.create_buffer(
            u64::from(num_blocks) * 256 * 4,
            storage,
            device_local,
            false,
        )?;
        let bin_totals_buffer = self.create_buffer(
            256 * 4,
            storage | vk::BufferUsageFlags::TRANSFER_DST,
            device_local,
            false,
        )?;
        let counter_buffer = self.create_buffer(
            4,
            storage | vk::BufferUsageFlags::TRANSFER_DST | vk::BufferUsageFlags::TRANSFER_SRC,
            device_local,
            false,
        )?;
        let vertices_buffer = self.create_buffer(
            u64::from(max_count) * 4 * vertex_size,
            storage | vk::BufferUsageFlags::VERTEX_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC,
            device_local,
            false,
        )?;
        // The quad index pattern depends only on the
        // quad ordinal, so one static buffer serves
        // every frame and every survivor count (the
        // indirect draw reads a prefix of it).
        let mut indices: Vec<u32> = Vec::with_capacity(max_count as usize * 6);
        for quad in 0..max_count {
            let base = quad * 4;
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        let indices_buffer = self.upload_buffer(
            bytemuck::cast_slice(&indices),
            vk::BufferUsageFlags::INDEX_BUFFER,
        )?;
        let indirect_buffer = self.create_buffer(
            20,
            storage | vk::BufferUsageFlags::INDIRECT_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC,
            device_local,
            false,
        )?;
        let params_buffer = self.create_buffer(
            std::mem::size_of::<crate::splat_gpu::SplatGpuParams>() as u64,
            storage,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
            true,
        )?;
        let world3 = [world[0], world[1], world[2]];
        params_buffer.write(&[crate::splat_gpu::SplatGpuParams::new(
            &packet.camera,
            &packet.transform,
            world3,
            packet.response,
            packet.shadow.as_ref(),
        )]);

        // The centre-test shadow texture: the CPU
        // map's depths verbatim (R32_SFLOAT), or a 1x1
        // zero when the layer casts no shadow test
        // (the descriptor must stay valid; the
        // shader's flag keeps it unsampled).
        let (shadow_size, shadow_depths): (u32, Vec<f32>) = match &packet.shadow {
            Some(map) => (map.size(), map.depths().to_vec()),
            None => (1, vec![0.0]),
        };
        let shadow_image = self.create_image(
            shadow_size,
            shadow_size,
            vk::Format::R32_SFLOAT,
            vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
        )?;
        let staging = self.create_buffer(
            (shadow_depths.len() * 4) as u64,
            vk::BufferUsageFlags::TRANSFER_SRC,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
            true,
        )?;
        staging.write(&shadow_depths);
        let shadow_handle = shadow_image.image;
        // SAFETY: the image and staging buffer are
        // live; the barriers move the image UNDEFINED
        // -> TRANSFER_DST -> SHADER_READ_ONLY around
        // the copy, inside one waited submission (the
        // upload_image pattern).
        self.submit_and_wait(|cmd| unsafe {
            let range = vk::ImageSubresourceRange::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .level_count(1)
                .layer_count(1);
            let to_dst = vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(shadow_handle)
                .subresource_range(range)
                .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE);
            self.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_dst],
            );
            let region = vk::BufferImageCopy::default()
                .image_subresource(
                    vk::ImageSubresourceLayers::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .layer_count(1),
                )
                .image_extent(vk::Extent3D {
                    width: shadow_size,
                    height: shadow_size,
                    depth: 1,
                });
            self.device.cmd_copy_buffer_to_image(
                cmd,
                staging.handle,
                shadow_handle,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[region],
            );
            let to_read = vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(shadow_handle)
                .subresource_range(range)
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(vk::AccessFlags::SHADER_READ);
            self.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_read],
            );
        })?;
        staging.destroy(device);
        // SAFETY: sampler creation with fixed
        // parameters (texelFetch ignores filtering;
        // NEAREST + CLAMP mirrors the scene sampler).
        let shadow_sampler = unsafe {
            device.create_sampler(
                &vk::SamplerCreateInfo::default()
                    .mag_filter(vk::Filter::NEAREST)
                    .min_filter(vk::Filter::NEAREST)
                    .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE),
                None,
            )
        }
        .map_err(vk_err("create splat shadow sampler"))?;

        // -- Descriptor layouts, pool, sets ----------
        let compute_stage = vk::ShaderStageFlags::COMPUTE;
        let ssbo = vk::DescriptorType::STORAGE_BUFFER;
        let project_bindings = [
            binding(0, ssbo, compute_stage),
            binding(1, ssbo, compute_stage),
            binding(2, ssbo, compute_stage),
            binding(3, ssbo, compute_stage),
            binding(4, ssbo, compute_stage),
            binding(5, vk::DescriptorType::COMBINED_IMAGE_SAMPLER, compute_stage),
        ];
        let sort_bindings = [
            binding(0, ssbo, compute_stage),
            binding(1, ssbo, compute_stage),
            binding(2, ssbo, compute_stage),
            binding(3, ssbo, compute_stage),
            binding(4, ssbo, compute_stage),
        ];
        let gather_bindings = [
            binding(0, ssbo, compute_stage),
            binding(1, ssbo, compute_stage),
            binding(2, ssbo, compute_stage),
            binding(3, ssbo, compute_stage),
            binding(4, ssbo, compute_stage),
        ];
        // SAFETY: layout creation from the binding
        // tables.
        let (project_layout, sort_layout, gather_layout) = unsafe {
            let make = |bindings: &[vk::DescriptorSetLayoutBinding]| {
                device.create_descriptor_set_layout(
                    &vk::DescriptorSetLayoutCreateInfo::default().bindings(bindings),
                    None,
                )
            };
            (
                make(&project_bindings).map_err(vk_err("splat project layout"))?,
                make(&sort_bindings).map_err(vk_err("splat sort layout"))?,
                make(&gather_bindings).map_err(vk_err("splat gather layout"))?,
            )
        };
        let pool_sizes = [
            vk::DescriptorPoolSize::default()
                .ty(ssbo)
                .descriptor_count(26),
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1),
        ];
        // SAFETY: pool creation with fixed sizes
        // (5 + 2*4 + 5 SSBOs, 1 sampler, 4 sets).
        let pool = unsafe {
            device.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .max_sets(4)
                    .pool_sizes(&pool_sizes),
                None,
            )
        }
        .map_err(vk_err("splat descriptor pool"))?;
        // SAFETY: set allocation from the pool above.
        let sets = unsafe {
            device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(pool)
                    .set_layouts(&[project_layout, sort_layout, sort_layout, gather_layout]),
            )
        }
        .map_err(vk_err("allocate splat sets"))?;
        let (project_set, sort_sets, gather_set) = (sets[0], [sets[1], sets[2]], sets[3]);
        let info = |buffer: &Buffer| {
            [vk::DescriptorBufferInfo::default()
                .buffer(buffer.handle)
                .range(vk::WHOLE_SIZE)]
        };
        let params_info = info(&params_buffer);
        let records_info = info(&records_buffer);
        let projected_info = info(&projected_buffer);
        let keys_a_info = info(&keys_a);
        let keys_b_info = info(&keys_b);
        let hist_info = info(&hist_buffer);
        let offsets_info = info(&offsets_buffer);
        let bin_totals_info = info(&bin_totals_buffer);
        let counter_info = info(&counter_buffer);
        let vertices_info = info(&vertices_buffer);
        let indirect_info = info(&indirect_buffer);
        let shadow_info = [vk::DescriptorImageInfo::default()
            .sampler(shadow_sampler)
            .image_view(shadow_image.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        macro_rules! ssbo_write {
            ($set:expr, $binding_index:expr, $buffer_info:expr) => {
                vk::WriteDescriptorSet::default()
                    .dst_set($set)
                    .dst_binding($binding_index)
                    .descriptor_type(ssbo)
                    .buffer_info($buffer_info)
            };
        }
        let mut writes = vec![
            ssbo_write!(project_set, 0, &params_info),
            ssbo_write!(project_set, 1, &records_info),
            ssbo_write!(project_set, 2, &projected_info),
            ssbo_write!(project_set, 3, &keys_a_info),
            ssbo_write!(project_set, 4, &counter_info),
            vk::WriteDescriptorSet::default()
                .dst_set(project_set)
                .dst_binding(5)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .image_info(&shadow_info),
            ssbo_write!(gather_set, 0, &projected_info),
            ssbo_write!(gather_set, 1, &keys_a_info),
            ssbo_write!(gather_set, 2, &counter_info),
            ssbo_write!(gather_set, 3, &vertices_info),
            ssbo_write!(gather_set, 4, &indirect_info),
        ];
        for (parity, set) in sort_sets.iter().enumerate() {
            let (in_info, out_info) = if parity == 0 {
                (&keys_a_info, &keys_b_info)
            } else {
                (&keys_b_info, &keys_a_info)
            };
            writes.push(ssbo_write!(*set, 0, in_info));
            writes.push(ssbo_write!(*set, 1, out_info));
            writes.push(ssbo_write!(*set, 2, &hist_info));
            writes.push(ssbo_write!(*set, 3, &offsets_info));
            writes.push(ssbo_write!(*set, 4, &bin_totals_info));
        }
        // SAFETY: every descriptor references a live
        // buffer/image owned by the state being built.
        unsafe { device.update_descriptor_sets(&writes, &[]) };

        // -- Pipelines -------------------------------
        let push_range = |size: u32| {
            vk::PushConstantRange::default()
                .stage_flags(compute_stage)
                .offset(0)
                .size(size)
        };
        // SAFETY: pipeline-layout creation from the
        // layouts above.
        let (project_pl_layout, sort_pl_layout, gather_pl_layout) = unsafe {
            let make = |layout: vk::DescriptorSetLayout, push_size: u32| {
                device.create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default()
                        .set_layouts(&[layout])
                        .push_constant_ranges(&[push_range(push_size)]),
                    None,
                )
            };
            (
                make(project_layout, 8).map_err(vk_err("splat project pipeline layout"))?,
                make(sort_layout, 16).map_err(vk_err("splat sort pipeline layout"))?,
                make(gather_layout, 12).map_err(vk_err("splat gather pipeline layout"))?,
            )
        };
        let project_module = self.shader_module(include_bytes!(concat!(
            env!("OUT_DIR"),
            "/splat_project.comp.spv"
        )))?;
        let hist_module = self.shader_module(include_bytes!(concat!(
            env!("OUT_DIR"),
            "/splat_radix_hist.comp.spv"
        )))?;
        let scan_module = self.shader_module(include_bytes!(concat!(
            env!("OUT_DIR"),
            "/splat_radix_scan.comp.spv"
        )))?;
        let scatter_module = self.shader_module(include_bytes!(concat!(
            env!("OUT_DIR"),
            "/splat_radix_scatter.comp.spv"
        )))?;
        let gather_module = self.shader_module(include_bytes!(concat!(
            env!("OUT_DIR"),
            "/splat_gather.comp.spv"
        )))?;
        let make_pipeline = |module: vk::ShaderModule,
                             layout: vk::PipelineLayout|
         -> Result<vk::Pipeline, RenderError> {
            let stage = vk::PipelineShaderStageCreateInfo::default()
                .stage(compute_stage)
                .module(module)
                .name(c"main");
            // SAFETY: the module is this crate's own
            // SPIR-V and the layout matches its
            // descriptor/push contract.
            unsafe {
                device.create_compute_pipelines(
                    vk::PipelineCache::null(),
                    &[vk::ComputePipelineCreateInfo::default()
                        .stage(stage)
                        .layout(layout)],
                    None,
                )
            }
            .map_err(|(_, result)| vk_err("create splat compute pipeline")(result))?
            .into_iter()
            .next()
            .ok_or_else(|| be("splat compute pipeline creation returned none"))
        };
        let project_pipeline = make_pipeline(project_module, project_pl_layout)?;
        let hist_pipeline = make_pipeline(hist_module, sort_pl_layout)?;
        let scan_pipeline = make_pipeline(scan_module, sort_pl_layout)?;
        let scatter_pipeline = make_pipeline(scatter_module, sort_pl_layout)?;
        let gather_pipeline = make_pipeline(gather_module, gather_pl_layout)?;
        // SAFETY: no pipeline references the modules
        // after creation.
        unsafe {
            for module in [
                project_module,
                hist_module,
                scan_module,
                scatter_module,
                gather_module,
            ] {
                device.destroy_shader_module(module, None);
            }
        }

        // Snapshot staging (host-visible readback of
        // the projected records + keys + tally).
        let host = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        let snap_projected = self.create_buffer(
            u64::from(max_count) * projected_size,
            vk::BufferUsageFlags::TRANSFER_DST,
            host,
            true,
        )?;
        let snap_keys = self.create_buffer(
            u64::from(max_count) * 16,
            vk::BufferUsageFlags::TRANSFER_DST,
            host,
            true,
        )?;
        let snap_counter = self.create_buffer(4, vk::BufferUsageFlags::TRANSFER_DST, host, true)?;
        let snap_vertices = self.create_buffer(
            u64::from(max_count) * 4 * vertex_size,
            vk::BufferUsageFlags::TRANSFER_DST,
            host,
            true,
        )?;
        let snap_indirect =
            self.create_buffer(20, vk::BufferUsageFlags::TRANSFER_DST, host, true)?;

        Ok(SplatGpuState {
            camera: packet.camera,
            world: world3,
            response: packet.response,
            shadow_map: packet.shadow.clone(),
            transform: packet.transform,
            frame_counts,
            frame_offsets,
            current_frame: 0,
            num_blocks,
            records: records_buffer,
            projected: projected_buffer,
            keys: [keys_a, keys_b],
            block_hist: hist_buffer,
            block_offsets: offsets_buffer,
            bin_totals: bin_totals_buffer,
            counter: counter_buffer,
            vertices: vertices_buffer,
            indices: indices_buffer,
            indirect: indirect_buffer,
            params: params_buffer,
            shadow_image,
            shadow_sampler,
            pool,
            project_layout,
            sort_layout,
            gather_layout,
            project_pipeline_layout: project_pl_layout,
            sort_pipeline_layout: sort_pl_layout,
            gather_pipeline_layout: gather_pl_layout,
            project_pipeline,
            hist_pipeline,
            scan_pipeline,
            scatter_pipeline,
            gather_pipeline,
            project_set,
            sort_sets,
            gather_set,
            snap_projected,
            snap_keys,
            snap_counter,
            snap_vertices,
            snap_indirect,
        })
    }

    /// Record one frame's on-device splat projection,
    /// sort and gather into `cmd`: fill the tally,
    /// project, twelve radix passes (hist, scan and
    /// scatter each), gather the quad stream and the
    /// indirect draw command, and make the stream
    /// visible to the vertex-input and draw-indirect
    /// stages.
    ///
    /// SAFETY: `gpu`'s resources are live and no other
    /// submission is reading them; the caller records
    /// this either as a submission of its own or at
    /// the head of the frame's submission, ahead of
    /// the splat draw.
    unsafe fn record_splat_compute(&self, gpu: &SplatGpuState, cmd: vk::CommandBuffer) {
        let device = &self.device;
        let count = gpu.frame_counts[gpu.current_frame];
        let frame_base = gpu.frame_offsets[gpu.current_frame];
        let compute = vk::PipelineStageFlags::COMPUTE_SHADER;
        let barrier = |src: vk::AccessFlags, dst: vk::AccessFlags| {
            vk::MemoryBarrier::default()
                .src_access_mask(src)
                .dst_access_mask(dst)
        };
        let sync = |src_stage: vk::PipelineStageFlags,
                    dst_stage: vk::PipelineStageFlags,
                    b: vk::MemoryBarrier| {
            // SAFETY: a plain memory barrier inside the
            // recorded stream; the stages/accesses are
            // the ones named at each call site.
            unsafe {
                device.cmd_pipeline_barrier(
                    cmd,
                    src_stage,
                    dst_stage,
                    vk::DependencyFlags::empty(),
                    &[b],
                    &[],
                    &[],
                );
            }
        };
        // SAFETY: every handle below is owned by `gpu`
        // and live for the state's lifetime; dispatches
        // are sized from the same counts the buffers
        // were built with.
        unsafe {
            device.cmd_fill_buffer(cmd, gpu.counter.handle, 0, 4, 0);
            sync(
                vk::PipelineStageFlags::TRANSFER,
                compute,
                barrier(
                    vk::AccessFlags::TRANSFER_WRITE,
                    vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE,
                ),
            );
            device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, gpu.project_pipeline);
            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                gpu.project_pipeline_layout,
                0,
                &[gpu.project_set],
                &[],
            );
            device.cmd_push_constants(
                cmd,
                gpu.project_pipeline_layout,
                vk::ShaderStageFlags::COMPUTE,
                0,
                bytemuck::bytes_of(&SplatProjectPush {
                    splat_count: count,
                    frame_base,
                }),
            );
            device.cmd_dispatch(cmd, count.div_ceil(256), 1, 1);
            let pass_sync = || {
                sync(
                    compute,
                    compute,
                    barrier(
                        vk::AccessFlags::SHADER_WRITE,
                        vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE,
                    ),
                );
            };
            for pass in 0..12_u32 {
                device.cmd_fill_buffer(cmd, gpu.bin_totals.handle, 0, 256 * 4, 0);
                sync(
                    vk::PipelineStageFlags::TRANSFER,
                    compute,
                    barrier(
                        vk::AccessFlags::TRANSFER_WRITE,
                        vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE,
                    ),
                );
                device.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::COMPUTE,
                    gpu.sort_pipeline_layout,
                    0,
                    &[gpu.sort_sets[(pass % 2) as usize]],
                    &[],
                );
                let push = SplatSortPush {
                    splat_count: count,
                    word: pass / 4,
                    shift: (pass % 4) * 8,
                    num_blocks: gpu.num_blocks,
                };
                device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, gpu.hist_pipeline);
                device.cmd_push_constants(
                    cmd,
                    gpu.sort_pipeline_layout,
                    vk::ShaderStageFlags::COMPUTE,
                    0,
                    bytemuck::bytes_of(&push),
                );
                device.cmd_dispatch(cmd, gpu.num_blocks, 1, 1);
                pass_sync();
                device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, gpu.scan_pipeline);
                device.cmd_push_constants(
                    cmd,
                    gpu.sort_pipeline_layout,
                    vk::ShaderStageFlags::COMPUTE,
                    0,
                    bytemuck::bytes_of(&push),
                );
                device.cmd_dispatch(cmd, 256, 1, 1);
                pass_sync();
                device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, gpu.scatter_pipeline);
                device.cmd_push_constants(
                    cmd,
                    gpu.sort_pipeline_layout,
                    vk::ShaderStageFlags::COMPUTE,
                    0,
                    bytemuck::bytes_of(&push),
                );
                device.cmd_dispatch(cmd, gpu.num_blocks, 1, 1);
            }
            pass_sync();
            device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, gpu.gather_pipeline);
            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                gpu.gather_pipeline_layout,
                0,
                &[gpu.gather_set],
                &[],
            );
            device.cmd_push_constants(
                cmd,
                gpu.gather_pipeline_layout,
                vk::ShaderStageFlags::COMPUTE,
                0,
                bytemuck::bytes_of(&SplatGatherPush {
                    splat_count: count,
                    width: gpu.camera.width,
                    height: gpu.camera.height,
                }),
            );
            device.cmd_dispatch(cmd, count.div_ceil(64), 1, 1);
            sync(
                compute,
                vk::PipelineStageFlags::VERTEX_INPUT | vk::PipelineStageFlags::DRAW_INDIRECT,
                barrier(
                    vk::AccessFlags::SHADER_WRITE,
                    vk::AccessFlags::VERTEX_ATTRIBUTE_READ
                        | vk::AccessFlags::INDEX_READ
                        | vk::AccessFlags::INDIRECT_COMMAND_READ,
                ),
            );
        }
    }
}

fn binding(
    index: u32,
    ty: vk::DescriptorType,
    stages: vk::ShaderStageFlags,
) -> vk::DescriptorSetLayoutBinding<'static> {
    vk::DescriptorSetLayoutBinding::default()
        .binding(index)
        .descriptor_type(ty)
        .descriptor_count(1)
        .stage_flags(stages)
}

impl RenderBackend for VulkanBackend {
    fn describe(&self) -> String {
        self.description.clone()
    }

    fn upload_scene(
        &mut self,
        scene: &PackedScene,
        width: u32,
        height: u32,
    ) -> Result<(), RenderError> {
        let device = &self.device;
        // -- Targets --------------------------------------
        let colour = self.create_image(
            width,
            height,
            vk::Format::R8G8B8A8_UNORM,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC,
            vk::ImageAspectFlags::COLOR,
        )?;
        let depth = self.create_image(
            width,
            height,
            vk::Format::D32_SFLOAT,
            vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
            vk::ImageAspectFlags::DEPTH,
        )?;
        let shadow = self.create_image(
            SHADOW_SIZE,
            SHADOW_SIZE,
            vk::Format::D32_SFLOAT,
            vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::DEPTH,
        )?;
        // SAFETY: sampler creation with fixed parameters.
        let shadow_sampler = unsafe {
            device.create_sampler(
                &vk::SamplerCreateInfo::default()
                    .mag_filter(vk::Filter::NEAREST)
                    .min_filter(vk::Filter::NEAREST)
                    .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE),
                None,
            )
        }
        .map_err(vk_err("create_sampler"))?;

        // -- Toon textures + samplers (gap G1) ------------
        // The scene's contract textures, or 1x1 dummies
        // when the scene carries no toon data.
        let dummy = |px: [u8; 4]| {
            crate::toon::ToonImage::solid(1, 1, px).expect("1x1 toon dummy is well-formed")
        };
        let (packed_tex, ramp_tex, face_tex, sphere_tex, params_tex) = match &scene.toon {
            Some(toon) => (
                toon.textures.packed.clone(),
                toon.textures.ramp.clone(),
                toon.textures.face_sdf.clone(),
                toon.textures.sphere.clone(),
                // Gap-fix: the per-ID parameter table,
                // or the built-in defaults when the
                // caller supplied none.
                match &toon.textures.params {
                    Some(params) => params.clone(),
                    None => crate::toon::ToonParams::default()
                        .to_image()
                        .expect("default toon params are in range"),
                },
            ),
            None => (
                dummy([255, 128, 0, 0]),
                dummy([255, 255, 255, 255]),
                dummy([128, 0, 0, 0]),
                dummy([255, 255, 255, 255]),
                dummy([0, 0, 0, 255]),
            ),
        };
        // Skin extension (V1): the packet's thickness
        // map, or a white dummy (thickness 1) that the
        // shader samples only in Map mode.
        let thickness_tex = match &scene.skin_thickness_map {
            Some(map) => map.clone(),
            None => dummy([255, 255, 255, 255]),
        };
        let toon_images = vec![
            self.upload_image(&packed_tex, vk::Format::R8G8B8A8_UNORM)?,
            self.upload_image(&ramp_tex, vk::Format::R8G8B8A8_UNORM)?,
            self.upload_image(&face_tex, vk::Format::R8G8B8A8_UNORM)?,
            self.upload_image(&sphere_tex, vk::Format::R8G8B8A8_UNORM)?,
            self.upload_image(&params_tex, vk::Format::R8G8B8A8_UNORM)?,
            self.upload_image(&thickness_tex, vk::Format::R8G8B8A8_UNORM)?,
        ];
        // -- Bake-set textures (C-3) ----------------------
        // The scene's resolved set, or the spec's defaults
        // resolved from an empty set (1x1 dummies carrying
        // the default pixels; the bake gate stays off and
        // nothing samples them).
        let bake_resolved = match &scene.bake_set {
            Some(resolved) => resolved.clone(),
            None => crate::bakeset::CharacterBakeSet::default().resolved(),
        };
        let mut bake_images = Vec::new();
        for tex in bake_resolved.images() {
            bake_images.push(self.upload_image(tex, vk::Format::R8G8B8A8_UNORM)?);
        }
        // Family B v2: upload every per-material albedo,
        // plus the white dummy bound for untextured
        // materials (factor x white = factor, so a mesh
        // needs no flag of its own; the scene flag below
        // only says the model carries textures at all).
        let mut albedo_images = Vec::new();
        for tex in &scene.albedos {
            albedo_images.push(self.upload_image(tex, vk::Format::R8G8B8A8_SRGB)?);
        }
        let albedo_dummy =
            self.upload_image(&dummy([255, 255, 255, 255]), vk::Format::R8G8B8A8_SRGB)?;
        // SAFETY: sampler creation with fixed parameters.
        // The toon data textures are sampled at the model's
        // paint UV set, whose islands may live in tiled space
        // (the canonical base's face island sits at v + 6).
        // The Blender reference graph samples its image
        // textures with repeat extension, so the toon
        // samplers repeat on U/V: CLAMP_TO_EDGE would pin
        // every out-of-range island to the edge row and
        // silently kill the SDF's spatial read (Phase 1
        // render-contract finding, 2026-11-30).
        let make_toon_sampler = |filter: vk::Filter| unsafe {
            device.create_sampler(
                &vk::SamplerCreateInfo::default()
                    .mag_filter(filter)
                    .min_filter(filter)
                    .address_mode_u(vk::SamplerAddressMode::REPEAT)
                    .address_mode_v(vk::SamplerAddressMode::REPEAT)
                    .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE),
                None,
            )
        };
        let toon_linear_sampler =
            make_toon_sampler(vk::Filter::LINEAR).map_err(vk_err("toon linear sampler"))?;
        let toon_nearest_sampler =
            make_toon_sampler(vk::Filter::NEAREST).map_err(vk_err("toon nearest sampler"))?;

        // -- Render passes --------------------------------
        let colour_attachment = vk::AttachmentDescription::default()
            .format(vk::Format::R8G8B8A8_UNORM)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .final_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL);
        let depth_attachment = vk::AttachmentDescription::default()
            .format(vk::Format::D32_SFLOAT)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::DONT_CARE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .final_layout(vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL);
        let colour_ref = vk::AttachmentReference::default()
            .attachment(0)
            .layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL);
        let depth_ref = vk::AttachmentReference::default()
            .attachment(1)
            .layout(vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL);
        let subpass = vk::SubpassDescription::default()
            .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
            .color_attachments(std::slice::from_ref(&colour_ref))
            .depth_stencil_attachment(&depth_ref);
        let main_deps = [
            vk::SubpassDependency::default()
                .src_subpass(vk::SUBPASS_EXTERNAL)
                .dst_subpass(0)
                .src_stage_mask(
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
                        | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS,
                )
                .dst_stage_mask(
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
                        | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS,
                )
                .dst_access_mask(
                    vk::AccessFlags::COLOR_ATTACHMENT_WRITE
                        | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE,
                ),
            vk::SubpassDependency::default()
                .src_subpass(0)
                .dst_subpass(vk::SUBPASS_EXTERNAL)
                .src_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
                .dst_stage_mask(vk::PipelineStageFlags::TRANSFER)
                .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
                .dst_access_mask(vk::AccessFlags::TRANSFER_READ),
        ];
        // SAFETY: render-pass creation; attachments and
        // references above outlive the call.
        let render_pass = unsafe {
            device.create_render_pass(
                &vk::RenderPassCreateInfo::default()
                    .attachments(&[colour_attachment, depth_attachment])
                    .subpasses(std::slice::from_ref(&subpass))
                    .dependencies(&main_deps),
                None,
            )
        }
        .map_err(vk_err("create_render_pass"))?;

        let shadow_attachment = vk::AttachmentDescription::default()
            .format(vk::Format::D32_SFLOAT)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .final_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
        let shadow_ref = vk::AttachmentReference::default()
            .attachment(0)
            .layout(vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL);
        let shadow_subpass = vk::SubpassDescription::default()
            .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
            .depth_stencil_attachment(&shadow_ref);
        let shadow_deps = [
            vk::SubpassDependency::default()
                .src_subpass(vk::SUBPASS_EXTERNAL)
                .dst_subpass(0)
                .src_stage_mask(
                    vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS
                        | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS,
                )
                .dst_stage_mask(vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS)
                .dst_access_mask(vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE),
            vk::SubpassDependency::default()
                .src_subpass(0)
                .dst_subpass(vk::SUBPASS_EXTERNAL)
                .src_stage_mask(vk::PipelineStageFlags::LATE_FRAGMENT_TESTS)
                .dst_stage_mask(vk::PipelineStageFlags::FRAGMENT_SHADER)
                .src_access_mask(vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE)
                .dst_access_mask(vk::AccessFlags::SHADER_READ),
        ];
        let shadow_pass = unsafe {
            device.create_render_pass(
                &vk::RenderPassCreateInfo::default()
                    .attachments(&[shadow_attachment])
                    .subpasses(std::slice::from_ref(&shadow_subpass))
                    .dependencies(&shadow_deps),
                None,
            )
        }
        .map_err(vk_err("create_shadow_pass"))?;

        // SAFETY: framebuffers bind the views created above.
        let framebuffer = unsafe {
            device.create_framebuffer(
                &vk::FramebufferCreateInfo::default()
                    .render_pass(render_pass)
                    .attachments(&[colour.view, depth.view])
                    .width(width)
                    .height(height)
                    .layers(1),
                None,
            )
        }
        .map_err(vk_err("create_framebuffer"))?;
        let shadow_framebuffer = unsafe {
            device.create_framebuffer(
                &vk::FramebufferCreateInfo::default()
                    .render_pass(shadow_pass)
                    .attachments(&[shadow.view])
                    .width(SHADOW_SIZE)
                    .height(SHADOW_SIZE)
                    .layers(1),
                None,
            )
        }
        .map_err(vk_err("create_shadow_framebuffer"))?;

        // -- Descriptor layouts ---------------------------
        let v = vk::ShaderStageFlags::VERTEX;
        let f = vk::ShaderStageFlags::FRAGMENT;
        let ubo = vk::DescriptorType::UNIFORM_BUFFER;
        let ssbo = vk::DescriptorType::STORAGE_BUFFER;
        let cis = vk::DescriptorType::COMBINED_IMAGE_SAMPLER;
        let char_bindings = [
            binding(0, ubo, v | f),
            // Joint matrices: the vertex stage skins with
            // them; the fragment stage's face branch reads
            // the head joint's rotation (gap G1).
            binding(1, ssbo, v | f),
            binding(2, ssbo, v),
            binding(3, ssbo, v),
            binding(4, ssbo, v),
            binding(5, ssbo, v),
            binding(6, ssbo, v),
            binding(7, ssbo, v),
            binding(8, ssbo, v),
            binding(9, ssbo, v),
            binding(10, ssbo, v),
            binding(11, ssbo, v),
            binding(12, ssbo, v),
            binding(13, cis, f),
            // Toon contract (gap G1): packed (linear),
            // UV rows, outline rows, ramp, face SDF,
            // sphere map, packed again (NEAREST, ID only).
            binding(14, cis, f),
            binding(15, ssbo, v),
            binding(16, ssbo, v),
            binding(17, cis, f),
            binding(18, cis, f),
            binding(19, cis, f),
            binding(20, cis, f),
            // Family B: the shared base-colour texture.
            binding(21, cis, f),
            // Gap-fix: per-ID parameter table (fragment),
            // planar UV rows + shading-normal rows
            // (vertex).
            binding(22, cis, f),
            binding(23, ssbo, v),
            binding(24, ssbo, v),
            // Skin extension (V1): thickness map.
            binding(25, cis, f),
            // Contact AO (B1): per-vertex occlusion,
            // written by the ray-query pass, read by
            // the vertex stage.
            binding(26, ssbo, v),
            // C-3: the bake-set’s eleven samplers in
            // BakeSlot order (fragment stage; the
            // outline-width sampler is vertex-stage
            // too — outline.vert samples it with
            // textureLod), then the vertex-colour
            // control rows (vertex stage: character +
            // outline). Main’s extensions hold
            // 22..=26, so the bake set takes the free
            // range 27..=37 and the control rows 38.
            binding(27, cis, f),
            binding(28, cis, f),
            binding(29, cis, f),
            binding(30, cis, f),
            binding(31, cis, f),
            binding(32, cis, f),
            binding(33, cis, f),
            binding(34, cis, f),
            binding(35, cis, f),
            binding(36, cis, f),
            binding(37, cis, v | f),
            binding(38, ssbo, v),
            // Jiggle stage (V3): the displaced positions
            // written by the jiggle dispatch, read by the
            // character vertex stage when the jiggle
            // block is active (jiggle0.x = 1).
            binding(39, ssbo, v),
        ];
        let set_bindings = [
            binding(0, ubo, v | f),
            binding(1, vk::DescriptorType::COMBINED_IMAGE_SAMPLER, f),
            binding(2, ssbo, v),
            // Toon contract (env-set/1): the shared ramp, so
            // a toon-bound set piece shades by the same rows
            // as the character. Bound always (the 1x1 dummy
            // ramp when the scene carries no toon data); the
            // shader reads it only for bound pieces.
            binding(3, cis, f),
        ];
        let c = vk::ShaderStageFlags::COMPUTE;
        let compute_bindings: Vec<_> = (0..12).map(|i| binding(i, ssbo, c)).collect();
        // SAFETY: layout creation from the binding tables.
        let char_layout = unsafe {
            device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&char_bindings),
                None,
            )
        }
        .map_err(vk_err("char layout"))?;
        let set_layout = unsafe {
            device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&set_bindings),
                None,
            )
        }
        .map_err(vk_err("set layout"))?;
        let compute_layout = unsafe {
            device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&compute_bindings),
                None,
            )
        }
        .map_err(vk_err("compute layout"))?;
        // Jiggle stage (V3): the jiggle.comp set —
        // bindings per paramblocks.json (in positions,
        // region weights, region offsets, out positions).
        let jiggle_bindings: Vec<_> = (0..4).map(|i| binding(i, ssbo, c)).collect();
        let jiggle_layout = unsafe {
            device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&jiggle_bindings),
                None,
            )
        }
        .map_err(vk_err("jiggle layout"))?;

        // Pool sizes scale with the mesh count: per mesh
        // the char set carries 18 SSBOs + 20 samplers and
        // the compute set 12 SSBOs; the set-piece set adds
        // one of each kind. Slack covers the shared UBO
        // writes.
        let mesh_count = scene.meshes.len() as u32;
        let pool_sizes = [
            vk::DescriptorPoolSize::default()
                .ty(ubo)
                .descriptor_count(16),
            vk::DescriptorPoolSize::default()
                .ty(ssbo)
                .descriptor_count(mesh_count * 35 + 16),
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(mesh_count * 20 + 8),
        ];
        let pool = unsafe {
            device.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .max_sets(mesh_count * 3 + 8)
                    .pool_sizes(&pool_sizes),
                None,
            )
        }
        .map_err(vk_err("descriptor pool"))?;

        // -- Shared dynamic buffers -----------------------
        let host = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        let uniforms_buffer = self.create_buffer(
            std::mem::size_of::<Uniforms>() as u64,
            vk::BufferUsageFlags::UNIFORM_BUFFER,
            host,
            true,
        )?;
        let sun_dir = V3::new(
            f64::from(scene.sun[0]),
            f64::from(scene.sun[1]),
            f64::from(scene.sun[2]),
        );
        let (
            toon0,
            mut toon1,
            head_forward,
            head_right,
            toon2,
            toon3,
            toon4,
            toon5,
            toon6,
            toon7,
            surf0,
            surf1,
            surf2,
            surf3,
            surf4,
            toon8,
            toon9,
        ) = match &scene.toon {
            Some(toon) => {
                let s = &toon.settings;
                (
                    [1.0, s.warm_cool, s.outline_width_m, s.rim_strength],
                    [s.head_joint as f32, s.sdf_softness, 0.0, 0.0],
                    [
                        s.head_forward_local[0],
                        s.head_forward_local[1],
                        s.head_forward_local[2],
                        0.0,
                    ],
                    [
                        s.head_right_local[0],
                        s.head_right_local[1],
                        s.head_right_local[2],
                        0.0,
                    ],
                    [
                        s.shadow_tint[0],
                        s.shadow_tint[1],
                        s.shadow_tint[2],
                        s.shadow_tint_factor,
                    ],
                    [
                        s.exposure,
                        s.world_saturation,
                        s.world_value,
                        s.value_enhance,
                    ],
                    [
                        s.blush_color[0],
                        s.blush_color[1],
                        s.blush_color[2],
                        s.blush_strength,
                    ],
                    [
                        s.lip_color[0],
                        s.lip_color[1],
                        s.lip_color[2],
                        s.lip_strength,
                    ],
                    [s.nose_strength, s.band_frequency, s.band_mix, s.band_offset],
                    [s.band_window_lo, s.band_window_hi, s.band_view, 0.0],
                    [
                        s.wetness,
                        s.wet_waterline_m,
                        s.wet_softness_m,
                        s.wet_transmission,
                    ],
                    [
                        s.goosebumps_amount,
                        s.goosebumps_scale,
                        s.aniso_strength,
                        s.aniso_shift,
                    ],
                    [
                        s.emissive_color[0],
                        s.emissive_color[1],
                        s.emissive_color[2],
                        s.emissive_intensity,
                    ],
                    [
                        s.emissive_pulse_amplitude,
                        s.emissive_pulse_frequency_hz,
                        s.emissive_pulse_phase,
                        s.emissive_id as f32,
                    ],
                    [
                        s.scene_time_s,
                        s.aniso_exponent_scale,
                        s.wet_spec_exponent_scale,
                        0.0,
                    ],
                    [
                        s.eye_spec_scale,
                        s.tear_sheen,
                        s.skin_flush,
                        s.skin_spec_scale,
                    ],
                    [
                        s.blush_spread,
                        s.flush_color[0],
                        s.flush_color[1],
                        s.flush_color[2],
                    ],
                )
            }
            None => (
                [0.0; 4],
                [-1.0, 0.08, 0.0, 0.0],
                [0.0; 4],
                [0.0; 4],
                [0.0; 4],
                [1.0, 1.0, 1.0, 0.0],
                [0.0; 4],
                [0.0; 4],
                [0.0; 4],
                [0.0; 4],
                [0.0; 4],
                [0.0; 4],
                [0.0; 4],
                [0.0, 0.0, 0.0, -1.0],
                [0.0, 1.0, 1.0, 0.0],
                // Rung-1 identity: eye/skin spec at
                // the authored strength, no tear
                // glint, no flush, blush spread at
                // its identity gain.
                [1.0, 0.0, 0.0, 1.0],
                [0.5, 0.55, 0.18, 0.14],
            ),
        };
        // Family B: the albedo flag is a model property,
        // independent of the toon branch — set it from the
        // packed scene either way.
        toon1[2] = if scene.albedos.is_empty() { 0.0 } else { 1.0 };
        // Light groups: the output mode rides the slot
        // the toon extension reserved for it (toon1.w);
        // the display path writes 0.0 there, exactly what
        // the slot carried before the extension existed.
        toon1[3] = match scene.output_mode {
            OutputMode::Display => 0.0,
            OutputMode::Linear => 1.0,
        };
        // Reception (v2): the packet's per-class masks
        // and the lights' group ids ride beside the
        // energies as data. The default table (every
        // bit set) leaves every shader factor 1.0.
        let mut reception = [[0_u32; 4]; 4];
        for (class, mask) in scene.reception.iter().enumerate() {
            reception[class / 4][class % 4] = u32::from(*mask);
        }
        let light_groups = [
            f32::from(scene.sun_group),
            f32::from(scene.fill_group),
            0.0,
            0.0,
        ];
        // Skin extension (V1): the packet's parameter
        // block, filled from the one layout table in
        // crate::skin so the Rust and GLSL sides agree
        // by construction.
        let [skin0, skin1, skin2, skin3, skin4, skin5] = scene.skin.uniforms();
        // Contact-AO extension (B1): the packet's
        // parameter block, filled from the one layout
        // table in crate::contactao.
        let ao0 = scene.ao.uniforms();
        // Local lights (scene-3d/1): the packet array into
        // the fixed uniform rows; unused rows stay zeroed
        // (range 0 contributes nothing even if read).
        let mut local_arrays = (
            [[0.0_f32; 4]; 16],
            [[0.0_f32; 4]; 16],
            [[0.0_f32; 4]; 16],
            [[0.0_f32; 4]; 16],
        );
        for (i, l) in scene.local_lights.iter().take(16).enumerate() {
            local_arrays.0[i] = [l.position[0], l.position[1], l.position[2], l.range];
            local_arrays.1[i] = [l.color[0], l.color[1], l.color[2], l.energy];
            local_arrays.2[i] = [l.direction[0], l.direction[1], l.direction[2], l.outer_cos];
            local_arrays.3[i] = [l.inner_cos, l.kind as f32, f32::from(l.group), 0.0];
        }
        // Cel extension (SK-0702 law): the packet's
        // frozen spec, filled from the one layout table
        // in crate::cel. No spec (or a disabled spec)
        // uploads all-zero rows: the pre-cel block tail.
        let [cel0, cel1, cel2, cel3] = scene
            .cel
            .as_ref()
            .map(crate::cel::CelSpec::uniforms)
            .unwrap_or([[0.0; 4]; 4]);
        let uniforms = Uniforms {
            view_proj: scene.view_proj,
            light_view_proj: light_view_proj(sun_dir).to_f32_cols(),
            sun: scene.sun,
            fill: scene.fill,
            world: scene.world,
            camera_pos: scene.camera_pos,
            view: scene.view,
            toon0,
            toon1,
            head_forward,
            head_right,
            reception,
            light_groups,
            toon2,
            toon3,
            toon4,
            toon5,
            toon6,
            toon7,
            skin0,
            skin1,
            skin2,
            skin3,
            skin4,
            skin5,
            surf0,
            surf1,
            surf2,
            surf3,
            surf4,
            ao0,
            local_pos: local_arrays.0,
            local_col: local_arrays.1,
            local_dir: local_arrays.2,
            local_misc: local_arrays.3,
            local_meta: [scene.local_lights.len().min(16) as f32, 0.0, 0.0, 0.0],
            cel0,
            cel1,
            cel2,
            cel3,
            // Jiggle stage (V3): active exactly when the
            // packed scene carries jiggle data; the frame
            // path then runs the dispatch every frame
            // (zero offsets when the frame carries none),
            // so the displaced buffer the vertex stage
            // reads is always this frame's.
            jiggle0: [
                if scene.jiggle.is_some() { 1.0 } else { 0.0 },
                0.0,
                0.0,
                0.0,
            ],
            // The C-3 bake gate: on exactly when the scene
            // carries a resolved bake-set.
            bake0: [
                if scene.bake_set.is_some() { 1.0 } else { 0.0 },
                0.0,
                0.0,
                0.0,
            ],
            toon8,
            toon9,
        };
        uniforms_buffer.write(&[uniforms]);
        let joints_buffer = self.create_buffer(
            (scene.joint_count * 64) as u64,
            vk::BufferUsageFlags::STORAGE_BUFFER,
            host,
            true,
        )?;
        let mut weight_buffers = Vec::new();
        for mesh in &scene.meshes {
            // Sized for the mesh's morph-weight array (one
            // dummy float for target-less meshes, whose
            // weight buffer is never read through a range).
            let floats = mesh.target_count.max(1);
            weight_buffers.push(self.create_buffer(
                u64::from(floats) * 4,
                vk::BufferUsageFlags::STORAGE_BUFFER,
                host,
                true,
            )?);
        }
        let mesh_pushes: Vec<CharPush> = scene
            .meshes
            .iter()
            .map(|mesh| {
                let material = scene.materials[mesh.material];
                CharPush {
                    // COLOR_1 paint already carries the
                    // material's base colour (measured on
                    // the retrofit fixture: hair COLOR_1 ==
                    // its material factor exactly) —
                    // multiplying again would double-apply
                    // it. Exception: a constant-white paint
                    // carries no colour at all, so the
                    // factor is the colour (the admitted
                    // pins' convention) and multiplies.
                    base_color: if mesh.paint_from_color1 && !mesh.paint_is_white {
                        [1.0, 1.0, 1.0, 1.0]
                    } else {
                        material.base_color
                    },
                    roughness: material.roughness,
                    metallic: material.metallic,
                    overlay: if material.alpha_overlay { 1.0 } else { 0.0 },
                    _pad: 0.0,
                }
            })
            .collect();
        // The draw partition for the alpha-overlay pass,
        // in packed-mesh order.
        let mesh_overlay: Vec<bool> = scene
            .meshes
            .iter()
            .map(|mesh| scene.materials[mesh.material].alpha_overlay)
            .collect();

        // -- Meshes ---------------------------------------
        let mut meshes_gpu = Vec::new();
        // SAFETY: set allocation from the pool above.
        let char_sets = {
            let layouts: Vec<_> = scene.meshes.iter().map(|_| char_layout).collect();
            unsafe {
                device.allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(pool)
                        .set_layouts(&layouts),
                )
            }
            .map_err(vk_err("allocate char sets"))?
        };
        let compute_sets = {
            let layouts: Vec<_> = scene.meshes.iter().map(|_| compute_layout).collect();
            unsafe {
                device.allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(pool)
                        .set_layouts(&layouts),
                )
            }
            .map_err(vk_err("allocate compute sets"))?
        };
        // Jiggle stage (V3): the shared region-offsets
        // buffer (host-visible; written per frame before
        // the dispatch) and, when the scene carries
        // jiggle data, one jiggle descriptor set per mesh.
        let jiggle_offsets_buffer = self.create_buffer(
            (crate::jiggle::GPU_MAX_REGIONS * 16) as u64,
            vk::BufferUsageFlags::STORAGE_BUFFER,
            host,
            true,
        )?;
        jiggle_offsets_buffer.write(&[[0.0_f32; 4]; crate::jiggle::GPU_MAX_REGIONS]);
        let jiggle_sets: Vec<vk::DescriptorSet> = if scene.jiggle.is_some() {
            let layouts: Vec<_> = scene.meshes.iter().map(|_| jiggle_layout).collect();
            unsafe {
                device.allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(pool)
                        .set_layouts(&layouts),
                )
            }
            .map_err(vk_err("allocate jiggle sets"))?
        } else {
            Vec::new()
        };
        for (mi, mesh) in scene.meshes.iter().enumerate() {
            let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::INDEX_BUFFER;
            let sbuf = |data: &[u8]| self.upload_buffer(data, vk::BufferUsageFlags::STORAGE_BUFFER);
            let positions = sbuf(bytemuck::cast_slice(&mesh.positions))?;
            let normals = sbuf(bytemuck::cast_slice(&mesh.normals))?;
            let color0 = sbuf(bytemuck::cast_slice(&mesh.color0))?;
            let color1 = sbuf(bytemuck::cast_slice(&mesh.color1))?;
            let joints_b = sbuf(bytemuck::cast_slice(&mesh.joints))?;
            let weights_b = sbuf(bytemuck::cast_slice(&mesh.weights))?;
            // Empty morph arrays still need a (dummy) buffer:
            // Vulkan forbids null descriptors. One-entry
            // zero arrays stand in; the CSR ranges for such
            // meshes are all [0,0) so nothing reads them.
            let ranges_data: &[[u32; 2]] = if mesh.morph_ranges.is_empty() {
                &[[0, 0]]
            } else {
                &mesh.morph_ranges
            };
            let target_data: &[u32] = if mesh.morph_entry_target.is_empty() {
                &[0]
            } else {
                &mesh.morph_entry_target
            };
            let dpos_data: &[[f32; 4]] = if mesh.morph_entry_dpos.is_empty() {
                &[[0.0; 4]]
            } else {
                &mesh.morph_entry_dpos
            };
            let dnrm_data: &[[f32; 4]] = if mesh.morph_entry_dnrm.is_empty() {
                &[[0.0; 4]]
            } else {
                &mesh.morph_entry_dnrm
            };
            let ranges = sbuf(bytemuck::cast_slice(ranges_data))?;
            let targets = sbuf(bytemuck::cast_slice(target_data))?;
            let dpos = sbuf(bytemuck::cast_slice(dpos_data))?;
            let dnrm = sbuf(bytemuck::cast_slice(dnrm_data))?;
            // Toon rows (gap G1): UV sets and outline
            // normal + width. Always uploaded — the legacy
            // path never reads them, and a mesh without
            // UVs packs zeros (a defined sample point).
            let uv_b = sbuf(bytemuck::cast_slice(&mesh.uv))?;
            let outline_b = sbuf(bytemuck::cast_slice(&mesh.outline))?;
            // Gap-fix rows: planar UV (GAP-4) and the
            // shading normal (GAP-8). Always uploaded like
            // the UV rows; absent channels pack zeros with
            // the present flag down.
            let planar_b = sbuf(bytemuck::cast_slice(&mesh.planar))?;
            let toon_nrm_b = sbuf(bytemuck::cast_slice(&mesh.toon_normal))?;
            // C-3 control rows: always uploaded (the
            // loader packs neutral rows for meshes without
            // the attribute, and the bake gate keeps them
            // inert when the scene carries no bake-set).
            let control_b = sbuf(bytemuck::cast_slice(&mesh.control))?;
            let index_buffer = self.upload_buffer(bytemuck::cast_slice(&mesh.indices), usage)?;
            let out_positions = self.create_buffer(
                (mesh.vertex_count as u64) * 16,
                vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC,
                vk::MemoryPropertyFlags::DEVICE_LOCAL,
                false,
            )?;
            let out_normals = self.create_buffer(
                (mesh.vertex_count as u64) * 16,
                vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC,
                vk::MemoryPropertyFlags::DEVICE_LOCAL,
                false,
            )?;
            let stage_positions = self.create_buffer(
                (mesh.vertex_count as u64) * 16,
                vk::BufferUsageFlags::TRANSFER_DST,
                host,
                true,
            )?;
            let stage_normals = self.create_buffer(
                (mesh.vertex_count as u64) * 16,
                vk::BufferUsageFlags::TRANSFER_DST,
                host,
                true,
            )?;
            // Contact AO (B1): the per-vertex occlusion
            // buffer, zero-filled (the neutral state),
            // plus the AS-owned geometry copies on
            // ray-query devices.
            let occlusion = self.upload_buffer(
                &vec![0_u8; (mesh.vertex_count as usize) * 4],
                vk::BufferUsageFlags::STORAGE_BUFFER,
            )?;
            // Jiggle stage (V3): the region-weights SSBO
            // (from the packed jiggle data) and the
            // displaced-positions buffer the dispatch
            // writes. The out buffer is always created so
            // char binding 39 stays valid; without jiggle
            // data it is a dummy the shader never reads
            // (jiggle0.x = 0).
            let jiggle_weights = match &scene.jiggle {
                Some(jiggle) => Some(self.upload_buffer(
                    bytemuck::cast_slice(&jiggle.mesh_weights[mi]),
                    vk::BufferUsageFlags::STORAGE_BUFFER,
                )?),
                None => None,
            };
            let jiggle_out = self.create_buffer(
                (mesh.vertex_count as u64) * 16,
                vk::BufferUsageFlags::STORAGE_BUFFER,
                vk::MemoryPropertyFlags::DEVICE_LOCAL,
                false,
            )?;
            let as_input = vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS
                | vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR;
            let (ao_positions, ao_indices) = if self.rt_supported {
                let positions_copy = self.create_buffer(
                    (mesh.vertex_count as u64) * 16,
                    as_input | vk::BufferUsageFlags::TRANSFER_DST,
                    vk::MemoryPropertyFlags::DEVICE_LOCAL,
                    false,
                )?;
                let indices_copy =
                    self.upload_buffer(bytemuck::cast_slice(&mesh.indices), as_input)?;
                (Some(positions_copy), Some(indices_copy))
            } else {
                (None, None)
            };

            // Descriptor writes for the graphics set.
            let info = |buffer: &Buffer| {
                [vk::DescriptorBufferInfo::default()
                    .buffer(buffer.handle)
                    .range(vk::WHOLE_SIZE)]
            };
            let ubo_info = info(&uniforms_buffer);
            let joint_info = info(&joints_buffer);
            let pos_info = info(&positions);
            let nrm_info = info(&normals);
            let c0_info = info(&color0);
            let c1_info = info(&color1);
            let j_info = info(&joints_b);
            let w_info = info(&weights_b);
            let r_info = info(&ranges);
            let dp_info = info(&dpos);
            let dn_info = info(&dnrm);
            let t_info = info(&targets);
            let mw_info = info(&weight_buffers[mi]);
            let uv_info = info(&uv_b);
            let outline_info = info(&outline_b);
            let planar_info = info(&planar_b);
            let toon_nrm_info = info(&toon_nrm_b);
            let occ_info = info(&occlusion);
            let jiggle_out_info = info(&jiggle_out);
            let control_info = info(&control_b);
            // The bake-set samplers are scene-level: the
            // same eleven views for every mesh, in
            // BakeSlot order (bindings 27..=37).
            let bake_infos: Vec<[vk::DescriptorImageInfo; 1]> = bake_images
                .iter()
                .map(|image| {
                    [vk::DescriptorImageInfo::default()
                        .sampler(toon_linear_sampler)
                        .image_view(image.view)
                        .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)]
                })
                .collect();
            let shadow_info = [vk::DescriptorImageInfo::default()
                .sampler(shadow_sampler)
                .image_view(shadow.view)
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
            let toon_image_info = |index: usize, sampler: vk::Sampler| {
                [vk::DescriptorImageInfo::default()
                    .sampler(sampler)
                    .image_view(toon_images[index].view)
                    .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)]
            };
            let packed_info = toon_image_info(0, toon_linear_sampler);
            let ramp_info = toon_image_info(1, toon_linear_sampler);
            let face_info = toon_image_info(2, toon_linear_sampler);
            let sphere_info = toon_image_info(3, toon_linear_sampler);
            let packed_id_info = toon_image_info(0, toon_nearest_sampler);
            let params_info = toon_image_info(4, toon_nearest_sampler);
            let thickness_info = toon_image_info(5, toon_linear_sampler);
            let albedo_view = scene.materials[scene.meshes[mi].material]
                .albedo_slot
                .map(|slot| albedo_images[slot].view)
                .unwrap_or(albedo_dummy.view);
            let albedo_info = [vk::DescriptorImageInfo::default()
                .sampler(toon_linear_sampler)
                .image_view(albedo_view)
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
            let set = char_sets[mi];
            let write = |binding: u32, ty: vk::DescriptorType| {
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(binding)
                    .descriptor_type(ty)
            };
            let writes = [
                write(0, ubo).buffer_info(&ubo_info),
                write(1, ssbo).buffer_info(&joint_info),
                write(2, ssbo).buffer_info(&pos_info),
                write(3, ssbo).buffer_info(&nrm_info),
                write(4, ssbo).buffer_info(&c0_info),
                write(5, ssbo).buffer_info(&c1_info),
                write(6, ssbo).buffer_info(&j_info),
                write(7, ssbo).buffer_info(&w_info),
                write(8, ssbo).buffer_info(&r_info),
                write(9, ssbo).buffer_info(&dp_info),
                write(10, ssbo).buffer_info(&dn_info),
                write(11, ssbo).buffer_info(&t_info),
                write(12, ssbo).buffer_info(&mw_info),
                write(13, vk::DescriptorType::COMBINED_IMAGE_SAMPLER).image_info(&shadow_info),
                write(14, cis).image_info(&packed_info),
                write(15, ssbo).buffer_info(&uv_info),
                write(16, ssbo).buffer_info(&outline_info),
                write(17, cis).image_info(&ramp_info),
                write(18, cis).image_info(&face_info),
                write(19, cis).image_info(&sphere_info),
                write(20, cis).image_info(&packed_id_info),
                write(21, cis).image_info(&albedo_info),
                write(22, cis).image_info(&params_info),
                write(23, ssbo).buffer_info(&planar_info),
                write(24, ssbo).buffer_info(&toon_nrm_info),
                write(25, cis).image_info(&thickness_info),
                write(26, ssbo).buffer_info(&occ_info),
                write(38, ssbo).buffer_info(&control_info),
                write(39, ssbo).buffer_info(&jiggle_out_info),
                write(27, cis).image_info(&bake_infos[0]),
                write(28, cis).image_info(&bake_infos[1]),
                write(29, cis).image_info(&bake_infos[2]),
                write(30, cis).image_info(&bake_infos[3]),
                write(31, cis).image_info(&bake_infos[4]),
                write(32, cis).image_info(&bake_infos[5]),
                write(33, cis).image_info(&bake_infos[6]),
                write(34, cis).image_info(&bake_infos[7]),
                write(35, cis).image_info(&bake_infos[8]),
                write(36, cis).image_info(&bake_infos[9]),
                write(37, cis).image_info(&bake_infos[10]),
            ];
            // SAFETY: all referenced buffers/views are live
            // and owned by this scene.
            unsafe { device.update_descriptor_sets(&writes, &[]) };

            // Compute set (bindings per skin.comp).
            let cset = compute_sets[mi];
            let op_info = info(&out_positions);
            let on_info = info(&out_normals);
            let cwrite = |binding: u32| {
                vk::WriteDescriptorSet::default()
                    .dst_set(cset)
                    .dst_binding(binding)
                    .descriptor_type(ssbo)
            };
            let cwrites = [
                cwrite(0).buffer_info(&joint_info),
                cwrite(1).buffer_info(&pos_info),
                cwrite(2).buffer_info(&nrm_info),
                cwrite(3).buffer_info(&j_info),
                cwrite(4).buffer_info(&w_info),
                cwrite(5).buffer_info(&r_info),
                cwrite(6).buffer_info(&dp_info),
                cwrite(7).buffer_info(&dn_info),
                cwrite(8).buffer_info(&t_info),
                cwrite(9).buffer_info(&mw_info),
                cwrite(10).buffer_info(&op_info),
                cwrite(11).buffer_info(&on_info),
            ];
            unsafe { device.update_descriptor_sets(&cwrites, &[]) };

            // Jiggle set (bindings per jiggle.comp).
            let jiggle_set =
                if let (Some(weights), Some(&set)) = (&jiggle_weights, jiggle_sets.get(mi)) {
                    let wts_info = info(weights);
                    let off_info = info(&jiggle_offsets_buffer);
                    let jwrite = |binding: u32| {
                        vk::WriteDescriptorSet::default()
                            .dst_set(set)
                            .dst_binding(binding)
                            .descriptor_type(ssbo)
                    };
                    let jwrites = [
                        jwrite(0).buffer_info(&op_info),
                        jwrite(1).buffer_info(&wts_info),
                        jwrite(2).buffer_info(&off_info),
                        jwrite(3).buffer_info(&jiggle_out_info),
                    ];
                    // SAFETY: all referenced buffers are live
                    // and owned by this scene.
                    unsafe { device.update_descriptor_sets(&jwrites, &[]) };
                    Some(set)
                } else {
                    None
                };

            meshes_gpu.push(MeshGpu {
                set,
                compute_set: cset,
                index_buffer,
                index_count: mesh.indices.len() as u32,
                vertex_count: mesh.vertex_count,
                statics: vec![
                    positions, normals, color0, color1, joints_b, weights_b, ranges, targets, dpos,
                    dnrm, uv_b, outline_b, control_b,
                ],
                out_positions,
                out_normals,
                stage_positions,
                stage_normals,
                occlusion,
                ao_positions,
                ao_indices,
                jiggle_weights,
                jiggle_set,
                jiggle_out,
            });
        }

        // -- Set pieces -----------------------------------
        let draw_data = self.create_buffer(
            (scene.set_pieces.len() as u64) * std::mem::size_of::<PieceDrawRaw>() as u64,
            vk::BufferUsageFlags::STORAGE_BUFFER,
            host,
            true,
        )?;
        let draw_entries: Vec<PieceDrawRaw> = scene
            .set_pieces
            .iter()
            .map(|p| PieceDrawRaw {
                model: p.model,
                normal_cols: p.normal_cols,
                albedo_rough: p.albedo_rough,
                emission: p.emission,
                toon: p.toon,
                outline: p.outline,
            })
            .collect();
        draw_data.write(&draw_entries);
        let mut pieces_gpu = Vec::new();
        for piece in &scene.set_pieces {
            let mut interleaved = Vec::with_capacity(piece.positions.len() * 6);
            for (p, n) in piece.positions.iter().zip(piece.normals.iter()) {
                interleaved.extend_from_slice(p);
                interleaved.extend_from_slice(n);
            }
            let vertex_buffer = self.upload_buffer(
                bytemuck::cast_slice(&interleaved),
                vk::BufferUsageFlags::VERTEX_BUFFER,
            )?;
            let index_buffer = self.upload_buffer(
                bytemuck::cast_slice(&piece.indices),
                vk::BufferUsageFlags::INDEX_BUFFER,
            )?;
            // Contact AO (B1): AS-owned copies of the
            // piece geometry, ray-query devices only.
            let (ao_vertex, ao_index) = if self.rt_supported {
                let as_input = vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS
                    | vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR;
                let v = self.upload_buffer(bytemuck::cast_slice(&interleaved), as_input)?;
                let i = self.upload_buffer(bytemuck::cast_slice(&piece.indices), as_input)?;
                (Some(v), Some(i))
            } else {
                (None, None)
            };
            pieces_gpu.push(PieceGpu {
                vertex_buffer,
                index_buffer,
                index_count: piece.indices.len() as u32,
                ao_vertex,
                ao_index,
            });
        }
        // -- Splat layer -------------------------------
        let splats_gpu = match &scene.splats {
            Some(packed) if packed.splat_count > 0 => {
                let vertex_buffer = self.upload_buffer(
                    bytemuck::cast_slice(&packed.vertices),
                    vk::BufferUsageFlags::VERTEX_BUFFER,
                )?;
                let index_buffer = self.upload_buffer(
                    bytemuck::cast_slice(&packed.indices),
                    vk::BufferUsageFlags::INDEX_BUFFER,
                )?;
                Some(SplatGpu {
                    vertex_buffer,
                    index_buffer,
                    index_count: packed.indices.len() as u32,
                })
            }
            _ => None,
        };
        // The GPU splat layer (§6.1), when the scene
        // carries one with at least one non-empty
        // resident frame.
        let splat_gpu_state = match &scene.splat_gpu {
            Some(packet)
                if packet
                    .frames
                    .iter()
                    .map(|f| f.splats.len())
                    .max()
                    .unwrap_or(0)
                    > 0 =>
            {
                Some(self.build_splat_gpu(packet, scene.world)?)
            }
            _ => None,
        };
        let set_set = unsafe {
            device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(pool)
                    .set_layouts(&[set_layout]),
            )
        }
        .map_err(vk_err("allocate set set"))?[0];
        {
            let ubo_info = [vk::DescriptorBufferInfo::default()
                .buffer(uniforms_buffer.handle)
                .range(vk::WHOLE_SIZE)];
            let shadow_info = [vk::DescriptorImageInfo::default()
                .sampler(shadow_sampler)
                .image_view(shadow.view)
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
            let dd_info = [vk::DescriptorBufferInfo::default()
                .buffer(draw_data.handle)
                .range(vk::WHOLE_SIZE)];
            // The ramp (toon_images[1], linear sampler — the
            // same pairing the character set's binding 17
            // writes).
            let ramp_info = [vk::DescriptorImageInfo::default()
                .sampler(toon_linear_sampler)
                .image_view(toon_images[1].view)
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
            let writes = [
                vk::WriteDescriptorSet::default()
                    .dst_set(set_set)
                    .dst_binding(0)
                    .descriptor_type(ubo)
                    .buffer_info(&ubo_info),
                vk::WriteDescriptorSet::default()
                    .dst_set(set_set)
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(&shadow_info),
                vk::WriteDescriptorSet::default()
                    .dst_set(set_set)
                    .dst_binding(2)
                    .descriptor_type(ssbo)
                    .buffer_info(&dd_info),
                vk::WriteDescriptorSet::default()
                    .dst_set(set_set)
                    .dst_binding(3)
                    .descriptor_type(cis)
                    .image_info(&ramp_info),
            ];
            // SAFETY: referenced resources are live.
            unsafe { device.update_descriptor_sets(&writes, &[]) };
        }

        // -- Pipelines ------------------------------------
        let char_vert = self.shader_module(include_bytes!(concat!(
            env!("OUT_DIR"),
            "/character.vert.spv"
        )))?;
        let char_frag = self.shader_module(include_bytes!(concat!(
            env!("OUT_DIR"),
            "/character.frag.spv"
        )))?;
        let skin_vert =
            self.shader_module(include_bytes!(concat!(env!("OUT_DIR"), "/skin.vert.spv")))?;
        let depth_frag = self.shader_module(include_bytes!(concat!(
            env!("OUT_DIR"),
            "/depthonly.frag.spv"
        )))?;
        let set_vert =
            self.shader_module(include_bytes!(concat!(env!("OUT_DIR"), "/set.vert.spv")))?;
        let setoutline_vert = self.shader_module(include_bytes!(concat!(
            env!("OUT_DIR"),
            "/setoutline.vert.spv"
        )))?;
        let set_frag =
            self.shader_module(include_bytes!(concat!(env!("OUT_DIR"), "/set.frag.spv")))?;
        let setdepth_vert = self.shader_module(include_bytes!(concat!(
            env!("OUT_DIR"),
            "/setdepth.vert.spv"
        )))?;
        let skin_comp =
            self.shader_module(include_bytes!(concat!(env!("OUT_DIR"), "/skin.comp.spv")))?;
        let jiggle_comp =
            self.shader_module(include_bytes!(concat!(env!("OUT_DIR"), "/jiggle.comp.spv")))?;
        let outline_vert = self.shader_module(include_bytes!(concat!(
            env!("OUT_DIR"),
            "/outline.vert.spv"
        )))?;
        let outline_frag = self.shader_module(include_bytes!(concat!(
            env!("OUT_DIR"),
            "/outline.frag.spv"
        )))?;
        let splat_vert =
            self.shader_module(include_bytes!(concat!(env!("OUT_DIR"), "/splat.vert.spv")))?;
        let splat_frag =
            self.shader_module(include_bytes!(concat!(env!("OUT_DIR"), "/splat.frag.spv")))?;

        let char_push = vk::PushConstantRange::default()
            .stage_flags(v | f)
            .size(std::mem::size_of::<CharPush>() as u32);
        let set_push = vk::PushConstantRange::default().stage_flags(v).size(4);
        let compute_push = vk::PushConstantRange::default().stage_flags(c).size(4);
        // SAFETY: pipeline layouts from the layouts above.
        let char_pipeline_layout = unsafe {
            device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&[char_layout])
                    .push_constant_ranges(&[char_push]),
                None,
            )
        }
        .map_err(vk_err("char pipeline layout"))?;
        let set_pipeline_layout = unsafe {
            device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&[set_layout])
                    .push_constant_ranges(&[set_push]),
                None,
            )
        }
        .map_err(vk_err("set pipeline layout"))?;
        let compute_pipeline_layout = unsafe {
            device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&[compute_layout])
                    .push_constant_ranges(&[compute_push]),
                None,
            )
        }
        .map_err(vk_err("compute pipeline layout"))?;
        let jiggle_push = vk::PushConstantRange::default()
            .stage_flags(c)
            .size(std::mem::size_of::<JigglePush>() as u32);
        let jiggle_pipeline_layout = unsafe {
            device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&[jiggle_layout])
                    .push_constant_ranges(&[jiggle_push]),
                None,
            )
        }
        .map_err(vk_err("jiggle pipeline layout"))?;
        // The splat pipeline's layout is empty: the
        // quad stream is fully baked at pack time, so
        // the shaders read no descriptors, no uniforms,
        // no push constants.
        let splat_pipeline_layout = unsafe {
            device.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default(), None)
        }
        .map_err(vk_err("splat pipeline layout"))?;

        let stage = |module: vk::ShaderModule, stage_flags: vk::ShaderStageFlags| {
            vk::PipelineShaderStageCreateInfo::default()
                .stage(stage_flags)
                .module(module)
                .name(c"main")
        };
        let viewport_state = vk::PipelineViewportStateCreateInfo::default()
            .viewport_count(1)
            .scissor_count(1);
        let dynamic = vk::PipelineDynamicStateCreateInfo::default()
            .dynamic_states(&[vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR]);
        let raster = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(vk::CullModeFlags::NONE)
            .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
            .line_width(1.0);
        // The outline hull (Amendment A4): front faces
        // culled, so only the displaced shell's far side
        // rasterizes around the silhouette.
        let raster_front_cull = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(vk::CullModeFlags::FRONT)
            .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
            .line_width(1.0);
        let multisample = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let depth_stencil = vk::PipelineDepthStencilStateCreateInfo::default()
            .depth_test_enable(true)
            .depth_write_enable(true)
            .depth_compare_op(vk::CompareOp::LESS);
        // The hull tests against the body's depth but
        // does not write its own (it must not z-fight or
        // occlude the surface it rings).
        let depth_stencil_no_write = vk::PipelineDepthStencilStateCreateInfo::default()
            .depth_test_enable(true)
            .depth_write_enable(false)
            .depth_compare_op(vk::CompareOp::LESS);
        let blend_attachment = vk::PipelineColorBlendAttachmentState::default()
            .color_write_mask(vk::ColorComponentFlags::RGBA);
        let blend = vk::PipelineColorBlendStateCreateInfo::default()
            .attachments(std::slice::from_ref(&blend_attachment));
        let no_blend = vk::PipelineColorBlendStateCreateInfo::default();
        // The alpha-overlay blend (EyeShadowFilm route):
        // the "over" operator — SRC_ALPHA /
        // ONE_MINUS_SRC_ALPHA on colour, ONE /
        // ONE_MINUS_SRC_ALPHA on alpha so the readback
        // alpha stays a correct coverage composite. This
        // is what the Blender route's DITHERED
        // transparency approximates per pixel.
        let film_blend_attachment = vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
            .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::ONE)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .alpha_blend_op(vk::BlendOp::ADD)
            .color_write_mask(vk::ColorComponentFlags::RGBA);
        let film_blend = vk::PipelineColorBlendStateCreateInfo::default()
            .attachments(std::slice::from_ref(&film_blend_attachment));
        let empty_vertex = vk::PipelineVertexInputStateCreateInfo::default();
        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
            .topology(vk::PrimitiveTopology::TRIANGLE_LIST);

        let set_binding = vk::VertexInputBindingDescription::default()
            .binding(0)
            .stride(24)
            .input_rate(vk::VertexInputRate::VERTEX);
        let set_attrs = [
            vk::VertexInputAttributeDescription::default()
                .binding(0)
                .location(0)
                .format(vk::Format::R32G32B32_SFLOAT)
                .offset(0),
            vk::VertexInputAttributeDescription::default()
                .binding(0)
                .location(1)
                .format(vk::Format::R32G32B32_SFLOAT)
                .offset(12),
        ];
        let set_vertex = vk::PipelineVertexInputStateCreateInfo::default()
            .vertex_binding_descriptions(std::slice::from_ref(&set_binding))
            .vertex_attribute_descriptions(&set_attrs);
        // Splat quad stream (splat::SplatVertex is the
        // contract): clip position, conic + opacity,
        // colour, pixel offset.
        let splat_binding = vk::VertexInputBindingDescription::default()
            .binding(0)
            .stride(std::mem::size_of::<crate::splat::SplatVertex>() as u32)
            .input_rate(vk::VertexInputRate::VERTEX);
        let splat_attrs = [
            vk::VertexInputAttributeDescription::default()
                .binding(0)
                .location(0)
                .format(vk::Format::R32G32B32A32_SFLOAT)
                .offset(0),
            vk::VertexInputAttributeDescription::default()
                .binding(0)
                .location(1)
                .format(vk::Format::R32G32B32A32_SFLOAT)
                .offset(16),
            vk::VertexInputAttributeDescription::default()
                .binding(0)
                .location(2)
                .format(vk::Format::R32G32B32A32_SFLOAT)
                .offset(32),
            vk::VertexInputAttributeDescription::default()
                .binding(0)
                .location(3)
                .format(vk::Format::R32G32_SFLOAT)
                .offset(48),
        ];
        let splat_vertex = vk::PipelineVertexInputStateCreateInfo::default()
            .vertex_binding_descriptions(std::slice::from_ref(&splat_binding))
            .vertex_attribute_descriptions(&splat_attrs);

        let make_graphics = |stages: &[vk::PipelineShaderStageCreateInfo<'_>],
                             vertex_input: &vk::PipelineVertexInputStateCreateInfo<'_>,
                             layout: vk::PipelineLayout,
                             pass: vk::RenderPass,
                             blend_state: &vk::PipelineColorBlendStateCreateInfo<'_>,
                             raster_state: &vk::PipelineRasterizationStateCreateInfo<'_>,
                             depth_state: &vk::PipelineDepthStencilStateCreateInfo<'_>|
         -> Result<vk::Pipeline, RenderError> {
            let info = vk::GraphicsPipelineCreateInfo::default()
                .stages(stages)
                .vertex_input_state(vertex_input)
                .input_assembly_state(&input_assembly)
                .viewport_state(&viewport_state)
                .rasterization_state(raster_state)
                .multisample_state(&multisample)
                .depth_stencil_state(depth_state)
                .color_blend_state(blend_state)
                .dynamic_state(&dynamic)
                .layout(layout)
                .render_pass(pass);
            // SAFETY: all referenced state structs outlive
            // the call; shaders are this crate's modules.
            unsafe {
                device
                    .create_graphics_pipelines(vk::PipelineCache::null(), &[info], None)
                    .map_err(|(_, result)| vk_err("create_graphics_pipelines")(result))?
                    .into_iter()
                    .next()
                    .ok_or_else(|| be("pipeline creation returned none"))
            }
        };

        let char_pipeline = make_graphics(
            &[stage(char_vert, v), stage(char_frag, f)],
            &empty_vertex,
            char_pipeline_layout,
            render_pass,
            &blend,
            &raster,
            &depth_stencil,
        )?;
        let char_depth_pipeline = make_graphics(
            &[stage(skin_vert, v), stage(depth_frag, f)],
            &empty_vertex,
            char_pipeline_layout,
            shadow_pass,
            &no_blend,
            &raster,
            &depth_stencil,
        )?;
        // The alpha-overlay pipeline: the character
        // shaders again, with the film blend state and
        // no depth write (the hull's depth discipline —
        // test against the body, never occlude).
        let film_pipeline = make_graphics(
            &[stage(char_vert, v), stage(char_frag, f)],
            &empty_vertex,
            char_pipeline_layout,
            render_pass,
            &film_blend,
            &raster,
            &depth_stencil_no_write,
        )?;
        let outline_pipeline = make_graphics(
            &[stage(outline_vert, v), stage(outline_frag, f)],
            &empty_vertex,
            char_pipeline_layout,
            render_pass,
            &blend,
            &raster_front_cull,
            &depth_stencil_no_write,
        )?;
        let set_pipeline = make_graphics(
            &[stage(set_vert, v), stage(set_frag, f)],
            &set_vertex,
            set_pipeline_layout,
            render_pass,
            &blend,
            &raster,
            &depth_stencil,
        )?;
        // The set-piece hull (P4): the character hull's
        // raster discipline (front faces culled, depth
        // tested but never written) over the set vertex
        // input and layout, with the shared outline
        // fragment shader painting each piece's authored
        // ink colour.
        let set_outline_pipeline = make_graphics(
            &[stage(setoutline_vert, v), stage(outline_frag, f)],
            &set_vertex,
            set_pipeline_layout,
            render_pass,
            &blend,
            &raster_front_cull,
            &depth_stencil_no_write,
        )?;
        let set_depth_pipeline = make_graphics(
            &[stage(setdepth_vert, v), stage(depth_frag, f)],
            &set_vertex,
            set_pipeline_layout,
            shadow_pass,
            &no_blend,
            &raster,
            &depth_stencil,
        )?;
        // The splat pipeline: the film blend state and
        // no depth write, no descriptors — environment
        // splats composite over the opaque scene and
        // under the subject's own layers (DESIGN.md §1).
        let splat_pipeline = make_graphics(
            &[stage(splat_vert, v), stage(splat_frag, f)],
            &splat_vertex,
            splat_pipeline_layout,
            render_pass,
            &film_blend,
            &raster,
            &depth_stencil_no_write,
        )?;
        // SAFETY: compute pipeline from this crate's module.
        let compute_pipeline = unsafe {
            device
                .create_compute_pipelines(
                    vk::PipelineCache::null(),
                    &[vk::ComputePipelineCreateInfo::default()
                        .stage(stage(skin_comp, c))
                        .layout(compute_pipeline_layout)],
                    None,
                )
                .map_err(|(_, result)| vk_err("create_compute_pipelines")(result))?
                .into_iter()
                .next()
                .ok_or_else(|| be("compute pipeline creation returned none"))
        }?;
        // SAFETY: jiggle compute pipeline from this
        // crate's module, as with the skin pipeline.
        let jiggle_pipeline = unsafe {
            device
                .create_compute_pipelines(
                    vk::PipelineCache::null(),
                    &[vk::ComputePipelineCreateInfo::default()
                        .stage(stage(jiggle_comp, c))
                        .layout(jiggle_pipeline_layout)],
                    None,
                )
                .map_err(|(_, result)| vk_err("create_compute_pipelines")(result))?
                .into_iter()
                .next()
                .ok_or_else(|| be("jiggle pipeline creation returned none"))
        }?;

        // Shader modules can go now that pipelines exist.
        // SAFETY: no pipeline references the modules after
        // creation.
        unsafe {
            for module in [
                char_vert,
                char_frag,
                skin_vert,
                depth_frag,
                set_vert,
                setoutline_vert,
                set_frag,
                setdepth_vert,
                skin_comp,
                jiggle_comp,
                outline_vert,
                outline_frag,
                splat_vert,
                splat_frag,
            ] {
                device.destroy_shader_module(module, None);
            }
        }

        let readback = self.create_buffer(
            u64::from(width) * u64::from(height) * 4,
            vk::BufferUsageFlags::TRANSFER_DST,
            host,
            true,
        )?;

        self.scene = Some(SceneGpu {
            colour,
            depth,
            shadow,
            shadow_sampler,
            render_pass,
            shadow_pass,
            framebuffer,
            shadow_framebuffer,
            char_layout,
            set_layout,
            compute_layout,
            pool,
            char_pipeline,
            char_depth_pipeline,
            film_pipeline,
            outline_pipeline,
            set_outline_pipeline,
            set_pipeline,
            set_depth_pipeline,
            compute_pipeline,
            splat_pipeline,
            splat_pipeline_layout,
            splats: splats_gpu,
            splats_gpu: splat_gpu_state,
            toon_images,
            albedo_images,
            bake_images,
            albedo_dummy,
            toon_linear_sampler,
            toon_nearest_sampler,
            outline_enabled: scene
                .toon
                .as_ref()
                .is_some_and(|t| t.settings.outline_width_m > 0.0),
            mesh_overlay,
            char_pipeline_layout,
            set_pipeline_layout,
            compute_pipeline_layout,
            uniforms: uniforms_buffer,
            joints: joints_buffer,
            weight_buffers,
            draw_data,
            readback,
            meshes: meshes_gpu,
            mesh_pushes,
            pieces: pieces_gpu,
            piece_meta: scene.set_pieces.clone(),
            ao: scene.ao,
            jiggle_layout,
            jiggle_pipeline,
            jiggle_pipeline_layout,
            jiggle_offsets: jiggle_offsets_buffer,
            jiggle_regions: scene
                .jiggle
                .as_ref()
                .map(|jiggle| jiggle.region_count)
                .unwrap_or(0),
            set_set,
            width,
            height,
            clear: scene.clear_rgba,
        });
        Ok(())
    }

    fn render_frame(&mut self, draw: &DrawFrame) -> Result<RenderedFrame, RenderError> {
        // Contact AO (B1): prepare the ray-query pass
        // host-side when the scene's AO block is
        // enabled; it is recorded into this frame's
        // submission after the skinning compute, so the
        // draws consume this frame's occlusion. A
        // device without ray query refuses by name —
        // the effect is never silently dropped.
        let ao_prepared = if let Some(settings) = self
            .scene
            .as_ref()
            .map(|scene| scene.ao)
            .filter(|settings| settings.enabled)
        {
            if !self.rt_supported {
                return Err(be(
                    "contact AO is enabled but this device has no ray-query \
                     support (VK_KHR_ray_query)",
                ));
            }
            settings.validate()?;
            Some(self.prepare_frame_ao(draw)?)
        } else {
            None
        };
        let scene = self
            .scene
            .as_ref()
            .ok_or_else(|| be("render before upload"))?;
        // Dynamic data first (host writes, before submit).
        scene.joints.write(&draw.joint_matrices);
        for (i, weights) in draw.mesh_weights.iter().enumerate() {
            if weights.is_empty() {
                scene.weight_buffers[i].write(&[0.0_f32; 1]);
            } else {
                scene.weight_buffers[i].write(weights);
            }
        }
        // Jiggle stage (V3): write this frame's region
        // offsets before submission. Offsets against a
        // scene with no jiggle data, or a count that
        // disagrees with the packed region count, refuse
        // by name — the stage is never silently dropped.
        // A jiggle scene rendered without offsets writes
        // zeros: the dispatch still runs (the vertex
        // stage reads its output), at zero displacement.
        if let Some(offsets) = &draw.jiggle_offsets {
            if scene.jiggle_regions == 0 {
                return Err(be(
                    "jiggle offsets supplied but the scene carries no jiggle \
                     data (pack the scene with pack_jiggle)",
                ));
            }
            if offsets.len() != scene.jiggle_regions {
                return Err(be(format!(
                    "jiggle offsets: expected {} regions, got {}",
                    scene.jiggle_regions,
                    offsets.len()
                )));
            }
            scene.jiggle_offsets.write(offsets);
        } else if scene.jiggle_regions > 0 {
            scene
                .jiggle_offsets
                .write(&vec![[0.0_f32; 4]; scene.jiggle_regions]);
        }
        // Toy draw-data entry.
        for (i, piece) in scene.piece_meta.iter().enumerate() {
            if piece.is_toy {
                let (model, cols, albedo_rough, emission) = piece_draw_data(
                    draw.toy_model,
                    [
                        piece.albedo_rough[0],
                        piece.albedo_rough[1],
                        piece.albedo_rough[2],
                    ],
                    piece.albedo_rough[3],
                    [piece.emission[0], piece.emission[1], piece.emission[2]],
                    piece.emission[3],
                );
                let entry = PieceDrawRaw {
                    model,
                    normal_cols: cols,
                    albedo_rough,
                    emission,
                    toon: piece.toon,
                    outline: piece.outline,
                };
                let offset = (i * std::mem::size_of::<PieceDrawRaw>()) as isize;
                // SAFETY: draw_data is persistently mapped
                // and sized for all pieces; writes happen
                // between submissions only.
                unsafe {
                    let dst = scene
                        .draw_data
                        .mapped
                        .expect("draw data mapped")
                        .offset(offset);
                    std::ptr::copy_nonoverlapping(
                        bytemuck::bytes_of(&entry).as_ptr(),
                        dst,
                        std::mem::size_of::<PieceDrawRaw>(),
                    );
                }
            }
        }

        let device = &self.device;
        let jiggle_regions = scene.jiggle_regions as u32;
        let frame = draw.frame;
        let include_set = draw.include_set;
        let visible_meshes = &draw.visible_meshes;
        let width = scene.width;
        let height = scene.height;
        let clear_colour = scene.clear;
        // SAFETY: command recording references only live
        // scene resources; the submission is waited on
        // before any of them is reused or read.
        self.submit_and_wait(|cmd| unsafe {
            // Jiggle stage (V3): when the scene packs
            // jiggle data, skin every mesh into the out
            // buffers (the same compute path the
            // cross-check reads), then dispatch the
            // jiggle application over them; the character
            // vertex stage reads the displaced positions
            // at binding 39 (jiggle0.x = 1). The stage is
            // a pure translation: normals stay the
            // vertex stage's own skinned normals.
            if jiggle_regions > 0 {
                for mesh in scene.meshes.iter() {
                    device.cmd_bind_pipeline(
                        cmd,
                        vk::PipelineBindPoint::COMPUTE,
                        scene.compute_pipeline,
                    );
                    device.cmd_bind_descriptor_sets(
                        cmd,
                        vk::PipelineBindPoint::COMPUTE,
                        scene.compute_pipeline_layout,
                        0,
                        &[mesh.compute_set],
                        &[],
                    );
                    device.cmd_push_constants(
                        cmd,
                        scene.compute_pipeline_layout,
                        vk::ShaderStageFlags::COMPUTE,
                        0,
                        bytemuck::bytes_of(&mesh.vertex_count),
                    );
                    device.cmd_dispatch(cmd, mesh.vertex_count.div_ceil(256), 1, 1);
                }
                let skin_barrier = vk::MemoryBarrier::default()
                    .src_access_mask(vk::AccessFlags::SHADER_WRITE)
                    .dst_access_mask(vk::AccessFlags::SHADER_READ);
                device.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    vk::DependencyFlags::empty(),
                    &[skin_barrier],
                    &[],
                    &[],
                );
                for mesh in scene.meshes.iter() {
                    let Some(jiggle_set) = mesh.jiggle_set else {
                        continue;
                    };
                    device.cmd_bind_pipeline(
                        cmd,
                        vk::PipelineBindPoint::COMPUTE,
                        scene.jiggle_pipeline,
                    );
                    device.cmd_bind_descriptor_sets(
                        cmd,
                        vk::PipelineBindPoint::COMPUTE,
                        scene.jiggle_pipeline_layout,
                        0,
                        &[jiggle_set],
                        &[],
                    );
                    let push = JigglePush {
                        vertex_count: mesh.vertex_count,
                        region_count: jiggle_regions,
                    };
                    device.cmd_push_constants(
                        cmd,
                        scene.jiggle_pipeline_layout,
                        vk::ShaderStageFlags::COMPUTE,
                        0,
                        bytemuck::bytes_of(&push),
                    );
                    device.cmd_dispatch(cmd, mesh.vertex_count.div_ceil(256), 1, 1);
                }
                let jiggle_barrier = vk::MemoryBarrier::default()
                    .src_access_mask(vk::AccessFlags::SHADER_WRITE)
                    .dst_access_mask(vk::AccessFlags::SHADER_READ);
                device.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    vk::PipelineStageFlags::VERTEX_SHADER,
                    vk::DependencyFlags::empty(),
                    &[jiggle_barrier],
                    &[],
                    &[],
                );
            }

            // Contact AO (B1): skin every mesh into the
            // out buffers (the same compute path the
            // cross-check reads — the render itself
            // skins in the vertex shader), then run the
            // ray-query pass over the posed geometry.
            // All meshes take part as occluders, drawn
            // or not: a posed body grounds its
            // neighbours whether or not this frame
            // draws it.
            if let Some(prep) = &ao_prepared {
                for mesh in scene.meshes.iter() {
                    device.cmd_bind_pipeline(
                        cmd,
                        vk::PipelineBindPoint::COMPUTE,
                        scene.compute_pipeline,
                    );
                    device.cmd_bind_descriptor_sets(
                        cmd,
                        vk::PipelineBindPoint::COMPUTE,
                        scene.compute_pipeline_layout,
                        0,
                        &[mesh.compute_set],
                        &[],
                    );
                    device.cmd_push_constants(
                        cmd,
                        scene.compute_pipeline_layout,
                        vk::ShaderStageFlags::COMPUTE,
                        0,
                        bytemuck::bytes_of(&mesh.vertex_count),
                    );
                    device.cmd_dispatch(cmd, mesh.vertex_count.div_ceil(256), 1, 1);
                }
                let skin_barrier = vk::MemoryBarrier::default()
                    .src_access_mask(vk::AccessFlags::SHADER_WRITE)
                    .dst_access_mask(vk::AccessFlags::TRANSFER_READ);
                device.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    &[skin_barrier],
                    &[],
                    &[],
                );
                record_ao(device, cmd, prep);
            }

            // GPU splat path (§6.1): project + sort +
            // gather on-device at the head of the
            // frame's submission, ahead of every pass
            // that consumes the quad stream.
            if let Some(gpu) = &scene.splats_gpu {
                self.record_splat_compute(gpu, cmd);
            }
            // Shadow pass.
            let shadow_clear = [vk::ClearValue {
                depth_stencil: vk::ClearDepthStencilValue {
                    depth: 1.0,
                    stencil: 0,
                },
            }];
            device.cmd_begin_render_pass(
                cmd,
                &vk::RenderPassBeginInfo::default()
                    .render_pass(scene.shadow_pass)
                    .framebuffer(scene.shadow_framebuffer)
                    .render_area(vk::Rect2D {
                        offset: vk::Offset2D { x: 0, y: 0 },
                        extent: vk::Extent2D {
                            width: SHADOW_SIZE,
                            height: SHADOW_SIZE,
                        },
                    })
                    .clear_values(&shadow_clear),
                vk::SubpassContents::INLINE,
            );
            let shadow_viewport = [vk::Viewport::default()
                .width(SHADOW_SIZE as f32)
                .height(SHADOW_SIZE as f32)
                .max_depth(1.0)];
            device.cmd_set_viewport(cmd, 0, &shadow_viewport);
            let shadow_scissor = [vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: vk::Extent2D {
                    width: SHADOW_SIZE,
                    height: SHADOW_SIZE,
                },
            }];
            device.cmd_set_scissor(cmd, 0, &shadow_scissor);
            device.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                scene.char_depth_pipeline,
            );
            for (mi, mesh) in scene.meshes.iter().enumerate() {
                if !visible_meshes.get(mi).copied().unwrap_or(false) {
                    continue;
                }
                device.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    scene.char_pipeline_layout,
                    0,
                    &[mesh.set],
                    &[],
                );
                device.cmd_bind_index_buffer(
                    cmd,
                    mesh.index_buffer.handle,
                    0,
                    vk::IndexType::UINT32,
                );
                device.cmd_draw_indexed(cmd, mesh.index_count, 1, 0, 0, 0);
            }
            if include_set {
                device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    scene.set_depth_pipeline,
                );
                device.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    scene.set_pipeline_layout,
                    0,
                    &[scene.set_set],
                    &[],
                );
                for (pi, piece) in scene.pieces.iter().enumerate() {
                    if !scene.piece_meta[pi].visible(frame) {
                        continue;
                    }
                    device.cmd_push_constants(
                        cmd,
                        scene.set_pipeline_layout,
                        vk::ShaderStageFlags::VERTEX,
                        0,
                        bytemuck::bytes_of(&(pi as u32)),
                    );
                    device.cmd_bind_vertex_buffers(cmd, 0, &[piece.vertex_buffer.handle], &[0]);
                    device.cmd_bind_index_buffer(
                        cmd,
                        piece.index_buffer.handle,
                        0,
                        vk::IndexType::UINT32,
                    );
                    device.cmd_draw_indexed(cmd, piece.index_count, 1, 0, 0, 0);
                }
            }
            device.cmd_end_render_pass(cmd);

            // Main pass.
            let clears = [
                vk::ClearValue {
                    color: vk::ClearColorValue {
                        float32: clear_colour,
                    },
                },
                vk::ClearValue {
                    depth_stencil: vk::ClearDepthStencilValue {
                        depth: 1.0,
                        stencil: 0,
                    },
                },
            ];
            device.cmd_begin_render_pass(
                cmd,
                &vk::RenderPassBeginInfo::default()
                    .render_pass(scene.render_pass)
                    .framebuffer(scene.framebuffer)
                    .render_area(vk::Rect2D {
                        offset: vk::Offset2D { x: 0, y: 0 },
                        extent: vk::Extent2D { width, height },
                    })
                    .clear_values(&clears),
                vk::SubpassContents::INLINE,
            );
            let viewport = [vk::Viewport::default()
                .width(width as f32)
                .height(height as f32)
                .max_depth(1.0)];
            device.cmd_set_viewport(cmd, 0, &viewport);
            let scissor = [vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: vk::Extent2D { width, height },
            }];
            device.cmd_set_scissor(cmd, 0, &scissor);
            if include_set {
                device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, scene.set_pipeline);
                device.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    scene.set_pipeline_layout,
                    0,
                    &[scene.set_set],
                    &[],
                );
                for (pi, piece) in scene.pieces.iter().enumerate() {
                    if !scene.piece_meta[pi].visible(frame) {
                        continue;
                    }
                    device.cmd_push_constants(
                        cmd,
                        scene.set_pipeline_layout,
                        vk::ShaderStageFlags::VERTEX,
                        0,
                        bytemuck::bytes_of(&(pi as u32)),
                    );
                    device.cmd_bind_vertex_buffers(cmd, 0, &[piece.vertex_buffer.handle], &[0]);
                    device.cmd_bind_index_buffer(
                        cmd,
                        piece.index_buffer.handle,
                        0,
                        vk::IndexType::UINT32,
                    );
                    device.cmd_draw_indexed(cmd, piece.index_count, 1, 0, 0, 0);
                }
                // Set-piece inverted hulls (P4), main pass
                // only — the hull never casts into the
                // shadow map. Only pieces whose binding
                // authored a positive outline width draw;
                // a scene with none records no hull draws
                // and its frame is the pre-P4 frame
                // bit-for-bit.
                if scene
                    .piece_meta
                    .iter()
                    .any(|p| p.visible(frame) && p.outline[3] > 0.0)
                {
                    device.cmd_bind_pipeline(
                        cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        scene.set_outline_pipeline,
                    );
                    device.cmd_bind_descriptor_sets(
                        cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        scene.set_pipeline_layout,
                        0,
                        &[scene.set_set],
                        &[],
                    );
                    for (pi, piece) in scene.pieces.iter().enumerate() {
                        if !scene.piece_meta[pi].visible(frame)
                            || scene.piece_meta[pi].outline[3] <= 0.0
                        {
                            continue;
                        }
                        device.cmd_push_constants(
                            cmd,
                            scene.set_pipeline_layout,
                            vk::ShaderStageFlags::VERTEX,
                            0,
                            bytemuck::bytes_of(&(pi as u32)),
                        );
                        device.cmd_bind_vertex_buffers(
                            cmd,
                            0,
                            &[piece.vertex_buffer.handle],
                            &[0],
                        );
                        device.cmd_bind_index_buffer(
                            cmd,
                            piece.index_buffer.handle,
                            0,
                            vk::IndexType::UINT32,
                        );
                        device.cmd_draw_indexed(cmd, piece.index_count, 1, 0, 0, 0);
                    }
                }
            }
            device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, scene.char_pipeline);
            for (mi, mesh) in scene.meshes.iter().enumerate() {
                if !visible_meshes.get(mi).copied().unwrap_or(false) {
                    continue;
                }
                // Blend-class meshes draw in the overlay
                // pass below, never in the opaque pass.
                if scene.mesh_overlay[mi] {
                    continue;
                }
                device.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    scene.char_pipeline_layout,
                    0,
                    &[mesh.set],
                    &[],
                );
                device.cmd_push_constants(
                    cmd,
                    scene.char_pipeline_layout,
                    vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                    0,
                    bytemuck::bytes_of(&scene.mesh_pushes[mi]),
                );
                device.cmd_bind_index_buffer(
                    cmd,
                    mesh.index_buffer.handle,
                    0,
                    vk::IndexType::UINT32,
                );
                device.cmd_draw_indexed(cmd, mesh.index_count, 1, 0, 0, 0);
            }
            if let Some(gpu) = &scene.splats_gpu {
                // Splat pass, GPU path (§6.1): the
                // stream the compute chain at the head
                // of this submission produced, drawn by
                // the indirect command the gather wrote.
                device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    scene.splat_pipeline,
                );
                device.cmd_bind_vertex_buffers(cmd, 0, &[gpu.vertices.handle], &[0]);
                device.cmd_bind_index_buffer(cmd, gpu.indices.handle, 0, vk::IndexType::UINT32);
                device.cmd_draw_indexed_indirect(cmd, gpu.indirect.handle, 0, 1, 20);
            } else if let Some(splats) = &scene.splats {
                // Splat pass (DESIGN.md §1): the
                // environment composites over the
                // opaque scene — depth-tested against
                // it, writing no depth — before the
                // film overlay and the outline hull,
                // which are the subject's own layers
                // and always draw over the environment.
                device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    scene.splat_pipeline,
                );
                device.cmd_bind_vertex_buffers(cmd, 0, &[splats.vertex_buffer.handle], &[0]);
                device.cmd_bind_index_buffer(
                    cmd,
                    splats.index_buffer.handle,
                    0,
                    vk::IndexType::UINT32,
                );
                device.cmd_draw_indexed(cmd, splats.index_count, 1, 0, 0, 0);
            }
            if scene.mesh_overlay.iter().any(|overlay| *overlay) {
                // Alpha-overlay pass (EyeShadowFilm
                // route): blend-class meshes composite
                // over the opaque result — after every
                // opaque character mesh, so the film
                // blends over the face SDF surface it
                // hugs whatever the mesh order, and
                // before the outline hull. Depth test
                // stays on, depth write off (the film
                // pipeline's state). The shadow pass
                // above is unchanged: it is material-blind
                // and the film cast into it exactly as
                // before this route existed.
                device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, scene.film_pipeline);
                for (mi, mesh) in scene.meshes.iter().enumerate() {
                    if !visible_meshes.get(mi).copied().unwrap_or(false) {
                        continue;
                    }
                    if !scene.mesh_overlay[mi] {
                        continue;
                    }
                    device.cmd_bind_descriptor_sets(
                        cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        scene.char_pipeline_layout,
                        0,
                        &[mesh.set],
                        &[],
                    );
                    device.cmd_push_constants(
                        cmd,
                        scene.char_pipeline_layout,
                        vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                        0,
                        bytemuck::bytes_of(&scene.mesh_pushes[mi]),
                    );
                    device.cmd_bind_index_buffer(
                        cmd,
                        mesh.index_buffer.handle,
                        0,
                        vk::IndexType::UINT32,
                    );
                    device.cmd_draw_indexed(cmd, mesh.index_count, 1, 0, 0, 0);
                }
            }
            if scene.outline_enabled {
                // Inverted-hull outlines (Amendment A4),
                // main pass only — the hull never casts
                // into the shadow map.
                device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    scene.outline_pipeline,
                );
                for (mi, mesh) in scene.meshes.iter().enumerate() {
                    if !visible_meshes.get(mi).copied().unwrap_or(false) {
                        continue;
                    }
                    device.cmd_bind_descriptor_sets(
                        cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        scene.char_pipeline_layout,
                        0,
                        &[mesh.set],
                        &[],
                    );
                    device.cmd_push_constants(
                        cmd,
                        scene.char_pipeline_layout,
                        vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                        0,
                        bytemuck::bytes_of(&scene.mesh_pushes[mi]),
                    );
                    device.cmd_bind_index_buffer(
                        cmd,
                        mesh.index_buffer.handle,
                        0,
                        vk::IndexType::UINT32,
                    );
                    device.cmd_draw_indexed(cmd, mesh.index_count, 1, 0, 0, 0);
                }
            }
            device.cmd_end_render_pass(cmd);

            // Readback copy (colour is TRANSFER_SRC_OPTIMAL
            // after the render pass).
            device.cmd_copy_image_to_buffer(
                cmd,
                scene.colour.image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                scene.readback.handle,
                &[vk::BufferImageCopy::default()
                    .image_subresource(
                        vk::ImageSubresourceLayers::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .layer_count(1),
                    )
                    .image_extent(vk::Extent3D {
                        width,
                        height,
                        depth: 1,
                    })],
            );
        })?;

        let scene = self.scene.as_ref().expect("scene present");
        let byte_len = (width * height * 4) as usize;
        // SAFETY: readback is mapped and the submission has
        // completed (fence waited), so its contents are
        // final.
        let rgba = unsafe {
            let src = scene.readback.mapped.expect("readback mapped");
            std::slice::from_raw_parts(src, byte_len).to_vec()
        };
        // Contact AO (B1): the frame's submission has
        // completed (submit_and_wait discipline plus
        // the readback above), so the prepared pass
        // can be torn down.
        if let Some(prep) = ao_prepared {
            self.cleanup_ao(prep);
        }
        Ok(RenderedFrame {
            width,
            height,
            rgba,
        })
    }

    fn set_splat_transform(
        &mut self,
        transform: crate::splat::SplatTransform,
    ) -> Result<(), RenderError> {
        let scene = self
            .scene
            .as_mut()
            .ok_or_else(|| be("set_splat_transform before upload"))?;
        let gpu = scene
            .splats_gpu
            .as_mut()
            .ok_or_else(|| be("the uploaded scene carries no GPU splat layer"))?;
        gpu.transform = transform;
        let params = crate::splat_gpu::SplatGpuParams::new(
            &gpu.camera,
            &transform,
            gpu.world,
            gpu.response,
            gpu.shadow_map.as_ref(),
        );
        gpu.params.write(&[params]);
        Ok(())
    }

    fn set_splat_sequence_frame(&mut self, frame: usize) -> Result<(), RenderError> {
        let scene = self
            .scene
            .as_mut()
            .ok_or_else(|| be("set_splat_sequence_frame before upload"))?;
        let gpu = scene
            .splats_gpu
            .as_mut()
            .ok_or_else(|| be("the uploaded scene carries no GPU splat layer"))?;
        if frame >= gpu.frame_counts.len() {
            return Err(be(format!(
                "sequence frame {frame} outside the resident 0..{}",
                gpu.frame_counts.len()
            )));
        }
        gpu.current_frame = frame;
        Ok(())
    }

    fn splat_gpu_snapshot(&mut self) -> Result<crate::splat_gpu::SplatGpuSnapshot, RenderError> {
        let scene = self
            .scene
            .as_ref()
            .ok_or_else(|| be("splat_gpu_snapshot before upload"))?;
        let gpu = scene
            .splats_gpu
            .as_ref()
            .ok_or_else(|| be("the uploaded scene carries no GPU splat layer"))?;
        let count = gpu.frame_counts[gpu.current_frame] as usize;
        let projected_size = std::mem::size_of::<crate::splat_gpu::ProjectedRecord>() as u64;
        let vertex_size = std::mem::size_of::<crate::splat::SplatVertex>() as u64;
        let device = &self.device;
        self.submit_and_wait(|cmd| unsafe {
            self.record_splat_compute(gpu, cmd);
            let barrier = vk::MemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::SHADER_WRITE)
                .dst_access_mask(vk::AccessFlags::TRANSFER_READ);
            device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[barrier],
                &[],
                &[],
            );
            device.cmd_copy_buffer(
                cmd,
                gpu.projected.handle,
                gpu.snap_projected.handle,
                &[vk::BufferCopy::default().size(count as u64 * projected_size)],
            );
            device.cmd_copy_buffer(
                cmd,
                gpu.keys[0].handle,
                gpu.snap_keys.handle,
                &[vk::BufferCopy::default().size(count as u64 * 16)],
            );
            device.cmd_copy_buffer(
                cmd,
                gpu.counter.handle,
                gpu.snap_counter.handle,
                &[vk::BufferCopy::default().size(4)],
            );
            device.cmd_copy_buffer(
                cmd,
                gpu.vertices.handle,
                gpu.snap_vertices.handle,
                &[vk::BufferCopy::default().size(count as u64 * 4 * vertex_size)],
            );
            device.cmd_copy_buffer(
                cmd,
                gpu.indirect.handle,
                gpu.snap_indirect.handle,
                &[vk::BufferCopy::default().size(20)],
            );
        })?;
        let scene = self.scene.as_ref().expect("scene present");
        let gpu = scene.splats_gpu.as_ref().expect("gpu layer present");
        // SAFETY: the staging buffers are mapped and
        // the submission has completed (fence waited),
        // so their contents are final; the key walk
        // reads only the first `survivors` keys, each
        // naming a projected record below `count`.
        let (survivor_count, records, stream, draw_index_count) = unsafe {
            let survivors =
                *(gpu.snap_counter.mapped.expect("snapshot counter mapped") as *const u32) as usize;
            assert!(survivors <= count, "survivor tally exceeds the frame");
            let keys = std::slice::from_raw_parts(
                gpu.snap_keys.mapped.expect("snapshot keys mapped") as *const [u32; 4],
                count,
            );
            let projected = std::slice::from_raw_parts(
                gpu.snap_projected
                    .mapped
                    .expect("snapshot projected mapped")
                    as *const crate::splat_gpu::ProjectedRecord,
                count,
            );
            let records = keys[..survivors]
                .iter()
                .map(|key| projected[key[0] as usize])
                .collect::<Vec<_>>();
            let stream = std::slice::from_raw_parts(
                gpu.snap_vertices.mapped.expect("snapshot vertices mapped")
                    as *const crate::splat::SplatVertex,
                survivors * 4,
            )
            .to_vec();
            let draw_index_count =
                *(gpu.snap_indirect.mapped.expect("snapshot indirect mapped") as *const u32);
            (survivors, records, stream, draw_index_count)
        };
        Ok(crate::splat_gpu::SplatGpuSnapshot {
            records,
            survivor_count,
            stream,
            draw_index_count,
        })
    }

    fn skin_positions(
        &mut self,
        mesh_index: usize,
        joint_matrices: &[[f32; 16]],
        weights: &[f32],
    ) -> Result<SkinnedMesh, RenderError> {
        let scene = self
            .scene
            .as_ref()
            .ok_or_else(|| be("skin before upload"))?;
        scene.joints.write(joint_matrices);
        if weights.is_empty() {
            scene.weight_buffers[mesh_index].write(&[0.0_f32; 1]);
        } else {
            scene.weight_buffers[mesh_index].write(weights);
        }
        let mesh = &scene.meshes[mesh_index];
        let vertex_count = mesh.vertex_count;
        let device = &self.device;
        // SAFETY: compute dispatch + copies over live
        // buffers; waited before the read.
        self.submit_and_wait(|cmd| unsafe {
            device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, scene.compute_pipeline);
            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                scene.compute_pipeline_layout,
                0,
                &[mesh.compute_set],
                &[],
            );
            device.cmd_push_constants(
                cmd,
                scene.compute_pipeline_layout,
                vk::ShaderStageFlags::COMPUTE,
                0,
                bytemuck::bytes_of(&vertex_count),
            );
            device.cmd_dispatch(cmd, vertex_count.div_ceil(256), 1, 1);
            let barrier = vk::MemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::SHADER_WRITE)
                .dst_access_mask(vk::AccessFlags::TRANSFER_READ);
            device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[barrier],
                &[],
                &[],
            );
            let len = u64::from(vertex_count) * 16;
            device.cmd_copy_buffer(
                cmd,
                mesh.out_positions.handle,
                mesh.stage_positions.handle,
                &[vk::BufferCopy::default().size(len)],
            );
            device.cmd_copy_buffer(
                cmd,
                mesh.out_normals.handle,
                mesh.stage_normals.handle,
                &[vk::BufferCopy::default().size(len)],
            );
        })?;
        let scene = self.scene.as_ref().expect("scene present");
        let mesh = &scene.meshes[mesh_index];
        let read = |buffer: &Buffer| -> Vec<[f32; 3]> {
            // SAFETY: staging buffers are mapped and the
            // copy has completed.
            unsafe {
                let src = buffer.mapped.expect("staging mapped") as *const [f32; 4];
                let rows = std::slice::from_raw_parts(src, vertex_count as usize);
                rows.iter().map(|r| [r[0], r[1], r[2]]).collect()
            }
        };
        Ok((read(&mesh.stage_positions), read(&mesh.stage_normals)))
    }

    fn ao_occlusion(
        &mut self,
        triangles: &[crate::contactao::Triangle],
        points: &[([f32; 3], [f32; 3])],
        settings: &crate::contactao::AoSettings,
    ) -> Result<Vec<f32>, RenderError> {
        if !self.rt_supported {
            return Err(be(
                "contact AO requires a ray-query device (VK_KHR_ray_query)",
            ));
        }
        settings.validate()?;
        if triangles.len() > crate::contactao::MAX_TRIANGLES
            || points.len() > crate::contactao::MAX_POINTS
        {
            return Err(be("contact AO input over the standalone-pass bounds"));
        }
        if points.is_empty() {
            return Ok(Vec::new());
        }
        if triangles.is_empty() {
            return Ok(vec![0.0; points.len()]);
        }
        let as_input = vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS
            | vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR;
        let mut verts: Vec<[f32; 4]> = Vec::with_capacity(triangles.len() * 3);
        for tri in triangles {
            for corner in tri {
                verts.push([corner[0], corner[1], corner[2], 0.0]);
            }
        }
        let indices: Vec<u32> = (0..verts.len() as u32).collect();
        let vbuf = self.upload_buffer(bytemuck::cast_slice(&verts), as_input)?;
        let ibuf = self.upload_buffer(bytemuck::cast_slice(&indices), as_input)?;
        let host = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        let ssbo = vk::BufferUsageFlags::STORAGE_BUFFER;
        let pbuf = self.create_buffer((points.len() * 16) as u64, ssbo, host, true)?;
        let nbuf = self.create_buffer((points.len() * 16) as u64, ssbo, host, true)?;
        let obuf = self.create_buffer((points.len() * 4) as u64, ssbo, host, true)?;
        let point_rows: Vec<[f32; 4]> = points
            .iter()
            .map(|(p, _)| [p[0], p[1], p[2], 0.0])
            .collect();
        let normal_rows: Vec<[f32; 4]> = points
            .iter()
            .map(|(_, n)| [n[0], n[1], n[2], 0.0])
            .collect();
        pbuf.write(&point_rows);
        nbuf.write(&normal_rows);
        let geoms = [AoGeom {
            vertex_buffer: vbuf.handle,
            vertex_stride: 16,
            max_vertex: verts.len() as u32 - 1,
            index_buffer: ibuf.handle,
            index_count: indices.len() as u32,
            transform: AO_IDENTITY,
        }];
        let targets = [AoTarget {
            points: pbuf.handle,
            normals: nbuf.handle,
            occlusion: obuf.handle,
            count: points.len() as u32,
        }];
        let result = self
            .ao_prepare(&geoms, &targets, &[], settings)
            .and_then(|prep| {
                let recorded = self.submit_and_wait(|cmd| {
                    record_ao(&self.device, cmd, &prep);
                });
                let out = recorded.map(|()| {
                    // SAFETY: the submission completed, so
                    // the occlusion buffer's mapped contents
                    // are final.
                    unsafe {
                        let src = obuf.mapped.expect("occlusion mapped") as *const f32;
                        std::slice::from_raw_parts(src, points.len()).to_vec()
                    }
                });
                self.cleanup_ao(prep);
                out
            });
        vbuf.destroy(&self.device);
        ibuf.destroy(&self.device);
        pbuf.destroy(&self.device);
        nbuf.destroy(&self.device);
        obuf.destroy(&self.device);
        result
    }
}

// -- Contact AO (B1): ray-query engine -------------------

/// One BLAS geometry for the AO pass. Handles only;
/// the caller owns the buffers.
#[derive(Debug, Clone, Copy)]
struct AoGeom {
    vertex_buffer: vk::Buffer,
    vertex_stride: u64,
    max_vertex: u32,
    index_buffer: vk::Buffer,
    index_count: u32,
    /// Row-major 3x4 instance transform.
    transform: [f32; 12],
}

/// One AO dispatch target: sample points + normals
/// in, occlusion out (buffer handles; caller owns).
#[derive(Debug, Clone, Copy)]
struct AoTarget {
    points: vk::Buffer,
    normals: vk::Buffer,
    occlusion: vk::Buffer,
    count: u32,
}

/// The identity instance transform (row-major 3x4).
const AO_IDENTITY: [f32; 12] = [
    1.0, 0.0, 0.0, 0.0, //
    0.0, 1.0, 0.0, 0.0, //
    0.0, 0.0, 1.0, 0.0,
];

/// Push constants for contact_ao.comp (16 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct AoPush {
    radius_m: f32,
    bias_m: f32,
    dir_count: u32,
    point_count: u32,
}

/// The contact-AO engine: the ray-query compute
/// pipeline and its descriptor machinery, created
/// lazily on the first AO call so a backend that
/// never runs AO never pays for it.
struct AoEngine {
    as_dev: ash::khr::acceleration_structure::Device,
    pipeline: vk::Pipeline,
    pipeline_layout: vk::PipelineLayout,
    set_layout: vk::DescriptorSetLayout,
    pool: vk::DescriptorPool,
    /// Scratch offset alignment for AS builds.
    scratch_alignment: u64,
    /// Direction-table buffers by ray count (the
    /// table is data; uploaded once per count).
    dirs_cache: Vec<(u32, Buffer)>,
}

/// A prepared AO pass: everything `record_ao` needs,
/// built host-side; torn down by `cleanup_ao` after
/// the submission that recorded it completes.
struct AoPrepared {
    as_dev: ash::khr::acceleration_structure::Device,
    pipeline: vk::Pipeline,
    pipeline_layout: vk::PipelineLayout,
    pool: vk::DescriptorPool,
    geoms: Vec<AoGeom>,
    vertex_addrs: Vec<u64>,
    index_addrs: Vec<u64>,
    blas: Vec<vk::AccelerationStructureKHR>,
    blas_storage: Vec<Buffer>,
    tlas: vk::AccelerationStructureKHR,
    tlas_storage: Buffer,
    scratch: Buffer,
    scratch_offsets: Vec<u64>,
    instances: Buffer,
    instances_addr: u64,
    sets: Vec<vk::DescriptorSet>,
    targets: Vec<AoTarget>,
    copies: Vec<(vk::Buffer, vk::Buffer, u64)>,
    settings: crate::contactao::AoSettings,
}

fn align_up(value: u64, alignment: u64) -> u64 {
    if alignment <= 1 {
        value
    } else {
        (value + alignment - 1) & !(alignment - 1)
    }
}

/// Convert a column-major [f32; 16] model matrix
/// (the packet layout) to the row-major 3x4 of a
/// TLAS instance transform.
fn model_row3x4(m: [f32; 16]) -> [f32; 12] {
    [
        m[0], m[4], m[8], m[12], //
        m[1], m[5], m[9], m[13], //
        m[2], m[6], m[10], m[14],
    ]
}

/// The triangles geometry descriptor for one AO
/// geometry (device addresses only; the phantom
/// lifetime is tied to the geometry row it was built
/// from, though no bytes are borrowed).
fn ao_triangles_geometry<'a>(
    vertex_addr: u64,
    index_addr: u64,
    g: &'a AoGeom,
) -> vk::AccelerationStructureGeometryKHR<'a> {
    let triangles = vk::AccelerationStructureGeometryTrianglesDataKHR::default()
        .vertex_format(vk::Format::R32G32B32_SFLOAT)
        .vertex_data(vk::DeviceOrHostAddressConstKHR {
            device_address: vertex_addr,
        })
        .vertex_stride(g.vertex_stride)
        .max_vertex(g.max_vertex)
        .index_type(vk::IndexType::UINT32)
        .index_data(vk::DeviceOrHostAddressConstKHR {
            device_address: index_addr,
        });
    vk::AccelerationStructureGeometryKHR::default()
        .geometry_type(vk::GeometryTypeKHR::TRIANGLES)
        .geometry(vk::AccelerationStructureGeometryDataKHR { triangles })
        .flags(vk::GeometryFlagsKHR::OPAQUE)
}

/// Record a prepared AO pass into `cmd`: geometry
/// copies, BLAS builds, the TLAS build, one dispatch
/// per target, and the visibility barrier for the
/// consumers (vertex-stage reads in a render, host
/// reads after a standalone submit).
fn record_ao(device: &ash::Device, cmd: vk::CommandBuffer, prep: &AoPrepared) {
    // SAFETY: every handle in `prep` is live; the
    // caller waits on the submission before cleanup.
    unsafe {
        let as_dev = &prep.as_dev;
        if !prep.copies.is_empty() {
            for (src, dst, size) in &prep.copies {
                device.cmd_copy_buffer(cmd, *src, *dst, &[vk::BufferCopy::default().size(*size)]);
            }
            let barrier = vk::MemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(
                    vk::AccessFlags::ACCELERATION_STRUCTURE_READ_KHR
                        | vk::AccessFlags::ACCELERATION_STRUCTURE_WRITE_KHR,
                );
            device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::ACCELERATION_STRUCTURE_BUILD_KHR,
                vk::DependencyFlags::empty(),
                &[barrier],
                &[],
                &[],
            );
        }
        // BLAS builds.
        let geometries: Vec<_> = prep
            .geoms
            .iter()
            .enumerate()
            .map(|(i, g)| ao_triangles_geometry(prep.vertex_addrs[i], prep.index_addrs[i], g))
            .collect();
        let ranges: Vec<_> = prep
            .geoms
            .iter()
            .map(|g| {
                vk::AccelerationStructureBuildRangeInfoKHR::default()
                    .primitive_count(g.index_count / 3)
            })
            .collect();
        let scratch_addr = device.get_buffer_device_address(
            &vk::BufferDeviceAddressInfo::default().buffer(prep.scratch.handle),
        );
        let mut infos = Vec::with_capacity(prep.geoms.len());
        let mut range_slices = Vec::with_capacity(prep.geoms.len());
        for i in 0..prep.geoms.len() {
            infos.push(
                vk::AccelerationStructureBuildGeometryInfoKHR::default()
                    .ty(vk::AccelerationStructureTypeKHR::BOTTOM_LEVEL)
                    .flags(vk::BuildAccelerationStructureFlagsKHR::PREFER_FAST_TRACE)
                    .mode(vk::BuildAccelerationStructureModeKHR::BUILD)
                    .geometries(&geometries[i..i + 1])
                    .dst_acceleration_structure(prep.blas[i])
                    .scratch_data(vk::DeviceOrHostAddressKHR {
                        device_address: scratch_addr + prep.scratch_offsets[i],
                    }),
            );
            range_slices.push(&ranges[i..i + 1]);
        }
        as_dev.cmd_build_acceleration_structures(cmd, &infos, &range_slices);
        let as_barrier = vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::ACCELERATION_STRUCTURE_WRITE_KHR)
            .dst_access_mask(vk::AccessFlags::ACCELERATION_STRUCTURE_READ_KHR);
        device.cmd_pipeline_barrier(
            cmd,
            vk::PipelineStageFlags::ACCELERATION_STRUCTURE_BUILD_KHR,
            vk::PipelineStageFlags::ACCELERATION_STRUCTURE_BUILD_KHR,
            vk::DependencyFlags::empty(),
            &[as_barrier],
            &[],
            &[],
        );
        // TLAS build (scratch offset 0: the builds
        // above have completed behind the barrier).
        let tlas_geometry = vk::AccelerationStructureGeometryKHR::default()
            .geometry_type(vk::GeometryTypeKHR::INSTANCES)
            .geometry(vk::AccelerationStructureGeometryDataKHR {
                instances: vk::AccelerationStructureGeometryInstancesDataKHR::default()
                    .array_of_pointers(false)
                    .data(vk::DeviceOrHostAddressConstKHR {
                        device_address: prep.instances_addr,
                    }),
            })
            .flags(vk::GeometryFlagsKHR::OPAQUE);
        let tlas_geometries = [tlas_geometry];
        let tlas_info = vk::AccelerationStructureBuildGeometryInfoKHR::default()
            .ty(vk::AccelerationStructureTypeKHR::TOP_LEVEL)
            .flags(vk::BuildAccelerationStructureFlagsKHR::PREFER_FAST_TRACE)
            .mode(vk::BuildAccelerationStructureModeKHR::BUILD)
            .geometries(&tlas_geometries)
            .dst_acceleration_structure(prep.tlas)
            .scratch_data(vk::DeviceOrHostAddressKHR {
                device_address: scratch_addr,
            });
        let tlas_range = [vk::AccelerationStructureBuildRangeInfoKHR::default()
            .primitive_count(prep.geoms.len() as u32)];
        as_dev.cmd_build_acceleration_structures(cmd, &[tlas_info], &[&tlas_range]);
        let read_barrier = vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::ACCELERATION_STRUCTURE_WRITE_KHR)
            .dst_access_mask(vk::AccessFlags::SHADER_READ);
        device.cmd_pipeline_barrier(
            cmd,
            vk::PipelineStageFlags::ACCELERATION_STRUCTURE_BUILD_KHR,
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::DependencyFlags::empty(),
            &[read_barrier],
            &[],
            &[],
        );
        // Dispatches.
        device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, prep.pipeline);
        for (set, target) in prep.sets.iter().zip(&prep.targets) {
            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                prep.pipeline_layout,
                0,
                &[*set],
                &[],
            );
            let push = AoPush {
                radius_m: prep.settings.radius_m,
                bias_m: prep.settings.bias_m,
                dir_count: prep.settings.ray_count,
                point_count: target.count,
            };
            device.cmd_push_constants(
                cmd,
                prep.pipeline_layout,
                vk::ShaderStageFlags::COMPUTE,
                0,
                bytemuck::bytes_of(&push),
            );
            device.cmd_dispatch(cmd, target.count.div_ceil(256), 1, 1);
        }
        // Occlusion writes become visible to whatever
        // consumes them next.
        let out_barrier = vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::SHADER_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ | vk::AccessFlags::HOST_READ);
        device.cmd_pipeline_barrier(
            cmd,
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::PipelineStageFlags::ALL_COMMANDS,
            vk::DependencyFlags::empty(),
            &[out_barrier],
            &[],
            &[],
        );
    }
}

impl VulkanBackend {
    fn buffer_address(&self, buffer: vk::Buffer) -> u64 {
        // SAFETY: the buffer was created with
        // SHADER_DEVICE_ADDRESS on a device created
        // with bufferDeviceAddress enabled.
        unsafe {
            self.device
                .get_buffer_device_address(&vk::BufferDeviceAddressInfo::default().buffer(buffer))
        }
    }

    /// The AO engine, created on first use.
    fn ao_engine(&mut self) -> Result<&mut AoEngine, RenderError> {
        if self.ao_engine.is_none() {
            let mut as_props = vk::PhysicalDeviceAccelerationStructurePropertiesKHR::default();
            let mut props2 = vk::PhysicalDeviceProperties2::default().push_next(&mut as_props);
            // SAFETY: property query on the live
            // physical device.
            unsafe {
                self.instance
                    .get_physical_device_properties2(self.physical, &mut props2);
            }
            let scratch_alignment =
                u64::from(as_props.min_acceleration_structure_scratch_offset_alignment).max(1);
            let device = &self.device;
            let as_dev = ash::khr::acceleration_structure::Device::new(&self.instance, device);
            let ssbo = vk::DescriptorType::STORAGE_BUFFER;
            let stage = vk::ShaderStageFlags::COMPUTE;
            let binding = |b: u32, ty: vk::DescriptorType| {
                vk::DescriptorSetLayoutBinding::default()
                    .binding(b)
                    .descriptor_type(ty)
                    .descriptor_count(1)
                    .stage_flags(stage)
            };
            let bindings = [
                binding(0, vk::DescriptorType::ACCELERATION_STRUCTURE_KHR),
                binding(1, ssbo),
                binding(2, ssbo),
                binding(3, ssbo),
                binding(4, ssbo),
            ];
            // SAFETY: layout/pipeline/pool creation on
            // the live device; results checked.
            let set_layout = unsafe {
                device.create_descriptor_set_layout(
                    &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                    None,
                )
            }
            .map_err(vk_err("ao set layout"))?;
            let push_range = [vk::PushConstantRange::default()
                .stage_flags(stage)
                .size(std::mem::size_of::<AoPush>() as u32)];
            let pipeline_layout = unsafe {
                device.create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default()
                        .set_layouts(&[set_layout])
                        .push_constant_ranges(&push_range),
                    None,
                )
            }
            .map_err(vk_err("ao pipeline layout"))?;
            let module = self.shader_module(include_bytes!(concat!(
                env!("OUT_DIR"),
                "/contact_ao.comp.spv"
            )))?;
            let pipeline = unsafe {
                device.create_compute_pipelines(
                    vk::PipelineCache::null(),
                    &[vk::ComputePipelineCreateInfo::default()
                        .stage(
                            vk::PipelineShaderStageCreateInfo::default()
                                .stage(stage)
                                .module(module)
                                .name(c"main"),
                        )
                        .layout(pipeline_layout)],
                    None,
                )
            }
            .map_err(|(_, e)| vk_err("ao pipeline")(e))?[0];
            unsafe { device.destroy_shader_module(module, None) };
            let pool_sizes = [
                vk::DescriptorPoolSize::default()
                    .ty(vk::DescriptorType::ACCELERATION_STRUCTURE_KHR)
                    .descriptor_count(64),
                vk::DescriptorPoolSize::default()
                    .ty(ssbo)
                    .descriptor_count(256),
            ];
            let pool = unsafe {
                device.create_descriptor_pool(
                    &vk::DescriptorPoolCreateInfo::default()
                        .max_sets(64)
                        .pool_sizes(&pool_sizes),
                    None,
                )
            }
            .map_err(vk_err("ao pool"))?;
            self.ao_engine = Some(AoEngine {
                as_dev,
                pipeline,
                pipeline_layout,
                set_layout,
                pool,
                scratch_alignment,
                dirs_cache: Vec::new(),
            });
        }
        Ok(self.ao_engine.as_mut().expect("engine present"))
    }

    /// The direction-table buffer for a ray count,
    /// uploaded once per count and cached in the
    /// engine (the table is data — one upload serves
    /// every pass at that count).
    fn ao_dirs_buffer(&mut self, ray_count: u32) -> Result<vk::Buffer, RenderError> {
        self.ao_engine()?;
        if let Some(handle) = self
            .ao_engine
            .as_ref()
            .and_then(|e| e.dirs_cache.iter().find(|(n, _)| *n == ray_count))
            .map(|(_, b)| b.handle)
        {
            return Ok(handle);
        }
        let table = crate::contactao::direction_table(ray_count);
        let buffer = self.upload_buffer(
            bytemuck::cast_slice(&table),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let handle = buffer.handle;
        self.ao_engine
            .as_mut()
            .expect("engine present")
            .dirs_cache
            .push((ray_count, buffer));
        Ok(handle)
    }

    /// Host-side preparation of one AO pass: BLAS and
    /// TLAS creation, instance upload, descriptor
    /// sets. Recorded by `record_ao`; torn down by
    /// `cleanup_ao` once the submission completes.
    fn ao_prepare(
        &mut self,
        geoms: &[AoGeom],
        targets: &[AoTarget],
        copies: &[(vk::Buffer, vk::Buffer, u64)],
        settings: &crate::contactao::AoSettings,
    ) -> Result<AoPrepared, RenderError> {
        if targets.len() > 64 {
            return Err(be(format!(
                "contact AO target count {} over the 64-set pool bound",
                targets.len()
            )));
        }
        if geoms.is_empty() {
            return Err(be("contact AO pass with no geometry"));
        }
        let dirs = self.ao_dirs_buffer(settings.ray_count)?;
        let (as_dev, pipeline, pipeline_layout, set_layout, pool, scratch_alignment) = {
            let engine = self.ao_engine()?;
            (
                engine.as_dev.clone(),
                engine.pipeline,
                engine.pipeline_layout,
                engine.set_layout,
                engine.pool,
                engine.scratch_alignment,
            )
        };
        let device = &self.device;
        // SAFETY: the previous AO submission has been
        // waited on (submit discipline), so resetting
        // the pool cannot free in-flight sets.
        unsafe {
            device
                .reset_descriptor_pool(pool, vk::DescriptorPoolResetFlags::empty())
                .map_err(vk_err("ao pool reset"))?;
        }
        let as_usage = vk::BufferUsageFlags::ACCELERATION_STRUCTURE_STORAGE_KHR
            | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        let build_flags = vk::BuildAccelerationStructureFlagsKHR::PREFER_FAST_TRACE;
        // -- One BLAS per geometry ----------------------
        let mut blas = Vec::with_capacity(geoms.len());
        let mut blas_storage = Vec::with_capacity(geoms.len());
        let mut blas_addrs = Vec::with_capacity(geoms.len());
        let mut vertex_addrs = Vec::with_capacity(geoms.len());
        let mut index_addrs = Vec::with_capacity(geoms.len());
        let mut scratch_offsets = Vec::with_capacity(geoms.len());
        let mut scratch_cursor = 0_u64;
        for g in geoms {
            let vertex_addr = self.buffer_address(g.vertex_buffer);
            let index_addr = self.buffer_address(g.index_buffer);
            vertex_addrs.push(vertex_addr);
            index_addrs.push(index_addr);
            let geometry = ao_triangles_geometry(vertex_addr, index_addr, g);
            let geometries = [geometry];
            let info = vk::AccelerationStructureBuildGeometryInfoKHR::default()
                .ty(vk::AccelerationStructureTypeKHR::BOTTOM_LEVEL)
                .flags(build_flags)
                .mode(vk::BuildAccelerationStructureModeKHR::BUILD)
                .geometries(&geometries);
            let prims = g.index_count / 3;
            let mut sizes = vk::AccelerationStructureBuildSizesInfoKHR::default();
            // SAFETY: size query for a well-formed
            // single-geometry build description.
            unsafe {
                as_dev.get_acceleration_structure_build_sizes(
                    vk::AccelerationStructureBuildTypeKHR::DEVICE,
                    &info,
                    &[prims],
                    &mut sizes,
                );
            }
            let storage = self.create_buffer(
                sizes.acceleration_structure_size.max(1),
                as_usage,
                vk::MemoryPropertyFlags::DEVICE_LOCAL,
                false,
            )?;
            // SAFETY: creation on the live device at
            // the queried size.
            let handle = unsafe {
                as_dev.create_acceleration_structure(
                    &vk::AccelerationStructureCreateInfoKHR::default()
                        .buffer(storage.handle)
                        .size(sizes.acceleration_structure_size)
                        .ty(vk::AccelerationStructureTypeKHR::BOTTOM_LEVEL),
                    None,
                )
            }
            .map_err(vk_err("ao create blas"))?;
            blas_addrs.push(unsafe {
                as_dev.get_acceleration_structure_device_address(
                    &vk::AccelerationStructureDeviceAddressInfoKHR::default()
                        .acceleration_structure(handle),
                )
            });
            blas.push(handle);
            blas_storage.push(storage);
            scratch_cursor = align_up(scratch_cursor, scratch_alignment);
            scratch_offsets.push(scratch_cursor);
            scratch_cursor += sizes.build_scratch_size;
        }
        // -- Instances ----------------------------------
        let instances: Vec<vk::AccelerationStructureInstanceKHR> = geoms
            .iter()
            .zip(&blas_addrs)
            .map(|(g, addr)| vk::AccelerationStructureInstanceKHR {
                transform: vk::TransformMatrixKHR {
                    matrix: g.transform,
                },
                instance_custom_index_and_mask: vk::Packed24_8::new(0, 0xff),
                instance_shader_binding_table_record_offset_and_flags: vk::Packed24_8::new(
                    0,
                    vk::GeometryInstanceFlagsKHR::TRIANGLE_FACING_CULL_DISABLE.as_raw() as u8,
                ),
                acceleration_structure_reference: vk::AccelerationStructureReferenceKHR {
                    device_handle: *addr,
                },
            })
            .collect();
        let instance_bytes =
            instances.len() * std::mem::size_of::<vk::AccelerationStructureInstanceKHR>();
        let instances_buf = self.create_buffer(
            instance_bytes.max(1) as u64,
            vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS
                | vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
            true,
        )?;
        // SAFETY: the instances buffer is mapped and
        // sized for the slice; no GPU work reads it
        // until the recorded build runs.
        unsafe {
            let dst = instances_buf.mapped.expect("instances mapped");
            std::ptr::copy_nonoverlapping(instances.as_ptr() as *const u8, dst, instance_bytes);
        }
        let instances_addr = self.buffer_address(instances_buf.handle);
        // -- TLAS ---------------------------------------
        let tlas_geometry = vk::AccelerationStructureGeometryKHR::default()
            .geometry_type(vk::GeometryTypeKHR::INSTANCES)
            .geometry(vk::AccelerationStructureGeometryDataKHR {
                instances: vk::AccelerationStructureGeometryInstancesDataKHR::default()
                    .array_of_pointers(false)
                    .data(vk::DeviceOrHostAddressConstKHR {
                        device_address: instances_addr,
                    }),
            })
            .flags(vk::GeometryFlagsKHR::OPAQUE);
        let tlas_geometries = [tlas_geometry];
        let tlas_info = vk::AccelerationStructureBuildGeometryInfoKHR::default()
            .ty(vk::AccelerationStructureTypeKHR::TOP_LEVEL)
            .flags(build_flags)
            .mode(vk::BuildAccelerationStructureModeKHR::BUILD)
            .geometries(&tlas_geometries);
        let mut tlas_sizes = vk::AccelerationStructureBuildSizesInfoKHR::default();
        // SAFETY: as the BLAS size query.
        unsafe {
            as_dev.get_acceleration_structure_build_sizes(
                vk::AccelerationStructureBuildTypeKHR::DEVICE,
                &tlas_info,
                &[geoms.len() as u32],
                &mut tlas_sizes,
            );
        }
        let tlas_storage = self.create_buffer(
            tlas_sizes.acceleration_structure_size.max(1),
            as_usage,
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
            false,
        )?;
        // SAFETY: as the BLAS creation.
        let tlas = unsafe {
            as_dev.create_acceleration_structure(
                &vk::AccelerationStructureCreateInfoKHR::default()
                    .buffer(tlas_storage.handle)
                    .size(tlas_sizes.acceleration_structure_size)
                    .ty(vk::AccelerationStructureTypeKHR::TOP_LEVEL),
                None,
            )
        }
        .map_err(vk_err("ao create tlas"))?;
        // -- Scratch (one buffer: BLAS builds occupy
        // aligned regions; the TLAS build reuses
        // offset 0 behind its barrier).
        let scratch = self.create_buffer(
            scratch_cursor.max(tlas_sizes.build_scratch_size).max(1),
            as_usage,
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
            false,
        )?;
        // -- Descriptor sets ----------------------------
        let layouts = vec![set_layout; targets.len()];
        // SAFETY: allocation from the engine pool,
        // reset above.
        let sets = unsafe {
            device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(pool)
                    .set_layouts(&layouts),
            )
        }
        .map_err(vk_err("ao allocate sets"))?;
        for (set, target) in sets.iter().zip(targets) {
            let buf_info = |buffer: vk::Buffer| {
                [vk::DescriptorBufferInfo::default()
                    .buffer(buffer)
                    .range(vk::WHOLE_SIZE)]
            };
            let points_info = buf_info(target.points);
            let normals_info = buf_info(target.normals);
            let occ_info = buf_info(target.occlusion);
            let dirs_info = buf_info(dirs);
            let ssbo = vk::DescriptorType::STORAGE_BUFFER;
            let write = |binding: u32| {
                vk::WriteDescriptorSet::default()
                    .dst_set(*set)
                    .dst_binding(binding)
                    .descriptor_type(ssbo)
            };
            let writes = [
                write(1).buffer_info(&points_info),
                write(2).buffer_info(&normals_info),
                write(3).buffer_info(&occ_info),
                write(4).buffer_info(&dirs_info),
            ];
            // SAFETY: all referenced buffers are live
            // and owned by this pass.
            unsafe { device.update_descriptor_sets(&writes, &[]) };
            // The acceleration-structure write carries
            // its pNext struct; wire it directly (the
            // ash builder's push_next borrows the
            // temporary, which an array literal cannot
            // hold).
            let as_handles = [tlas];
            let mut as_info = vk::WriteDescriptorSetAccelerationStructureKHR::default()
                .acceleration_structures(&as_handles);
            let mut as_write = vk::WriteDescriptorSet::default()
                .dst_set(*set)
                .dst_binding(0)
                .descriptor_count(1)
                .descriptor_type(vk::DescriptorType::ACCELERATION_STRUCTURE_KHR);
            as_write.p_next = &mut as_info as *mut vk::WriteDescriptorSetAccelerationStructureKHR
                as *const std::ffi::c_void;
            // SAFETY: as_info outlives the update call.
            unsafe { device.update_descriptor_sets(&[as_write], &[]) };
        }
        Ok(AoPrepared {
            as_dev,
            pipeline,
            pipeline_layout,
            pool,
            geoms: geoms.to_vec(),
            vertex_addrs,
            index_addrs,
            blas,
            blas_storage,
            tlas,
            tlas_storage,
            scratch,
            scratch_offsets,
            instances: instances_buf,
            instances_addr,
            sets,
            targets: targets.to_vec(),
            copies: copies.to_vec(),
            settings: *settings,
        })
    }

    /// Tear down a prepared AO pass after its
    /// submission completed.
    fn cleanup_ao(&self, prep: AoPrepared) {
        // SAFETY: the submission that recorded the
        // pass has been waited on; every handle is
        // destroyed exactly once, here.
        unsafe {
            for handle in &prep.blas {
                prep.as_dev.destroy_acceleration_structure(*handle, None);
            }
            prep.as_dev.destroy_acceleration_structure(prep.tlas, None);
            let device = &self.device;
            for buffer in prep.blas_storage {
                buffer.destroy(device);
            }
            prep.tlas_storage.destroy(device);
            prep.scratch.destroy(device);
            prep.instances.destroy(device);
            let _ = device.reset_descriptor_pool(prep.pool, vk::DescriptorPoolResetFlags::empty());
        }
    }

    /// Collect the frame's AO geometry — posed
    /// character meshes as receivers and occluders,
    /// visible set pieces as occluders — and prepare
    /// the pass.
    fn prepare_frame_ao(&mut self, draw: &DrawFrame) -> Result<AoPrepared, RenderError> {
        let (geoms, targets, copies, settings) = {
            let scene = self
                .scene
                .as_ref()
                .ok_or_else(|| be("contact AO before upload"))?;
            let settings = scene.ao;
            let mut geoms = Vec::new();
            let mut targets = Vec::new();
            let mut copies = Vec::new();
            for mesh in &scene.meshes {
                let (Some(ao_pos), Some(ao_idx)) = (&mesh.ao_positions, &mesh.ao_indices) else {
                    return Err(be("contact AO: scene mesh lacks AS geometry copies"));
                };
                copies.push((
                    mesh.out_positions.handle,
                    ao_pos.handle,
                    u64::from(mesh.vertex_count) * 16,
                ));
                geoms.push(AoGeom {
                    vertex_buffer: ao_pos.handle,
                    vertex_stride: 16,
                    max_vertex: mesh.vertex_count - 1,
                    index_buffer: ao_idx.handle,
                    index_count: mesh.index_count,
                    transform: AO_IDENTITY,
                });
                targets.push(AoTarget {
                    points: mesh.out_positions.handle,
                    normals: mesh.out_normals.handle,
                    occlusion: mesh.occlusion.handle,
                    count: mesh.vertex_count,
                });
            }
            for (pi, piece) in scene.pieces.iter().enumerate() {
                let meta = &scene.piece_meta[pi];
                // The Toy's model matrix is per-frame
                // draw data; this rung does not chase
                // it (named limit in crate::contactao).
                if meta.is_toy || !meta.visible(draw.frame) {
                    continue;
                }
                let (Some(av), Some(ai)) = (&piece.ao_vertex, &piece.ao_index) else {
                    continue;
                };
                let vertex_count = (av.size / 24) as u32;
                if vertex_count == 0 || piece.index_count == 0 {
                    continue;
                }
                geoms.push(AoGeom {
                    vertex_buffer: av.handle,
                    vertex_stride: 24,
                    max_vertex: vertex_count - 1,
                    index_buffer: ai.handle,
                    index_count: piece.index_count,
                    transform: model_row3x4(meta.model),
                });
            }
            (geoms, targets, copies, settings)
        };
        if targets.is_empty() {
            return Err(be("contact AO: scene has no character meshes"));
        }
        self.ao_prepare(&geoms, &targets, &copies, &settings)
    }
}

impl Drop for VulkanBackend {
    fn drop(&mut self) {
        // SAFETY: queue idle first; then every handle this
        // backend created is destroyed exactly once, in
        // dependency order (users of a resource before the
        // resource).
        unsafe {
            let _ = self.device.device_wait_idle();
            if let Some(scene) = self.scene.take() {
                let device = &self.device;
                for mesh in scene.meshes {
                    for buffer in mesh.statics {
                        buffer.destroy(device);
                    }
                    mesh.index_buffer.destroy(device);
                    mesh.out_positions.destroy(device);
                    mesh.out_normals.destroy(device);
                    mesh.stage_positions.destroy(device);
                    mesh.stage_normals.destroy(device);
                    mesh.occlusion.destroy(device);
                    mesh.jiggle_out.destroy(device);
                    if let Some(buffer) = mesh.jiggle_weights {
                        buffer.destroy(device);
                    }
                    if let Some(buffer) = mesh.ao_positions {
                        buffer.destroy(device);
                    }
                    if let Some(buffer) = mesh.ao_indices {
                        buffer.destroy(device);
                    }
                }
                for piece in scene.pieces {
                    piece.vertex_buffer.destroy(device);
                    piece.index_buffer.destroy(device);
                    if let Some(buffer) = piece.ao_vertex {
                        buffer.destroy(device);
                    }
                    if let Some(buffer) = piece.ao_index {
                        buffer.destroy(device);
                    }
                }
                if let Some(splats) = scene.splats {
                    splats.vertex_buffer.destroy(device);
                    splats.index_buffer.destroy(device);
                }
                if let Some(gpu) = scene.splats_gpu {
                    for buffer in [
                        gpu.records,
                        gpu.projected,
                        gpu.block_hist,
                        gpu.block_offsets,
                        gpu.bin_totals,
                        gpu.counter,
                        gpu.vertices,
                        gpu.indices,
                        gpu.indirect,
                        gpu.params,
                        gpu.snap_projected,
                        gpu.snap_keys,
                        gpu.snap_counter,
                        gpu.snap_vertices,
                        gpu.snap_indirect,
                    ] {
                        buffer.destroy(device);
                    }
                    for buffer in gpu.keys {
                        buffer.destroy(device);
                    }
                    gpu.shadow_image.destroy(device);
                    device.destroy_sampler(gpu.shadow_sampler, None);
                    for pipeline in [
                        gpu.project_pipeline,
                        gpu.hist_pipeline,
                        gpu.scan_pipeline,
                        gpu.scatter_pipeline,
                        gpu.gather_pipeline,
                    ] {
                        device.destroy_pipeline(pipeline, None);
                    }
                    for layout in [
                        gpu.project_pipeline_layout,
                        gpu.sort_pipeline_layout,
                        gpu.gather_pipeline_layout,
                    ] {
                        device.destroy_pipeline_layout(layout, None);
                    }
                    device.destroy_descriptor_pool(gpu.pool, None);
                    for layout in [gpu.project_layout, gpu.sort_layout, gpu.gather_layout] {
                        device.destroy_descriptor_set_layout(layout, None);
                    }
                }
                scene.uniforms.destroy(device);
                scene.joints.destroy(device);
                for buffer in scene.weight_buffers {
                    buffer.destroy(device);
                }
                scene.draw_data.destroy(device);
                scene.readback.destroy(device);
                scene.jiggle_offsets.destroy(device);
                for pipeline in [
                    scene.char_pipeline,
                    scene.char_depth_pipeline,
                    scene.film_pipeline,
                    scene.outline_pipeline,
                    scene.set_outline_pipeline,
                    scene.set_pipeline,
                    scene.set_depth_pipeline,
                    scene.compute_pipeline,
                    scene.jiggle_pipeline,
                    scene.splat_pipeline,
                ] {
                    device.destroy_pipeline(pipeline, None);
                }
                device.destroy_sampler(scene.toon_linear_sampler, None);
                device.destroy_sampler(scene.toon_nearest_sampler, None);
                for image in scene.toon_images {
                    image.destroy(device);
                }
                for image in scene.albedo_images {
                    image.destroy(device);
                }
                for image in scene.bake_images {
                    image.destroy(device);
                }
                scene.albedo_dummy.destroy(device);
                for layout in [
                    scene.char_pipeline_layout,
                    scene.set_pipeline_layout,
                    scene.compute_pipeline_layout,
                    scene.jiggle_pipeline_layout,
                    scene.splat_pipeline_layout,
                ] {
                    device.destroy_pipeline_layout(layout, None);
                }
                device.destroy_framebuffer(scene.framebuffer, None);
                device.destroy_framebuffer(scene.shadow_framebuffer, None);
                device.destroy_render_pass(scene.render_pass, None);
                device.destroy_render_pass(scene.shadow_pass, None);
                device.destroy_descriptor_pool(scene.pool, None);
                for layout in [
                    scene.char_layout,
                    scene.set_layout,
                    scene.compute_layout,
                    scene.jiggle_layout,
                ] {
                    device.destroy_descriptor_set_layout(layout, None);
                }
                device.destroy_sampler(scene.shadow_sampler, None);
                scene.colour.destroy(device);
                scene.depth.destroy(device);
                scene.shadow.destroy(device);
            }
            if let Some(engine) = self.ao_engine.take() {
                let device = &self.device;
                for (_, buffer) in engine.dirs_cache {
                    buffer.destroy(device);
                }
                device.destroy_pipeline(engine.pipeline, None);
                device.destroy_pipeline_layout(engine.pipeline_layout, None);
                device.destroy_descriptor_pool(engine.pool, None);
                device.destroy_descriptor_set_layout(engine.set_layout, None);
            }
            self.device.destroy_fence(self.fence, None);
            self.device.destroy_command_pool(self.cmd_pool, None);
            self.device.destroy_device(None);
            self.instance.destroy_instance(None);
        }
    }
}
