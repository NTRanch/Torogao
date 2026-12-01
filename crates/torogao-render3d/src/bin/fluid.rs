//! render3d-fluid — the rung-1 driver for the fluid
//! capability (lane V4): runs a [`FluidSpec`] on the
//! Vulkan compute stages that mirror
//! `torogao_render3d::fluid`'s CPU reference, hashes the
//! readback state with the shared `hash_fields`, and
//! renders the liquid surface to a PNG through
//! `fluid_surface.vert/frag`.
//!
//! This bin is the crate's second unsafe island (ash
//! calls and mapped-memory writes, like
//! `backend::vulkan`): every handle it creates it
//! destroys, in reverse order, before returning.
//!
//! Device selection is explicit and verified: physical
//! devices are enumerated, their names printed, and the
//! first whose name contains `--device <substr>`
//! (default "A6000") is used; if none matches, the run
//! fails before any work is submitted. Nothing here
//! reads a clock for the simulation — steps are counted,
//! emitter rates are functions of step index — the only
//! timing measured is wall time for the report, which
//! never feeds the sim.
//!
//! Usage:
//!   render3d-fluid [--spec spec.json] [--steps N]
//!                  [--out frame.png] [--device SUBSTR]
//!                  [--control-off | --control-budget]
//!
//! Exit codes: 0 = ran (controls report their verdict
//! in the JSON), 1 = failure, 4 = a control did NOT
//! trip when it had to.

use std::ffi::CStr;
use std::io::Cursor;
use std::time::Instant;

use ash::vk;
use torogao_render3d::error::read_file;
use torogao_render3d::fluid::{
    EmitterSpec, FluidError, FluidSim, FluidSpec, census_of, hash_fields,
};

/// Wall-clock bound for one step submission (ns).
const SUBMIT_TIMEOUT_NS: u64 = 30_000_000_000;
/// Render target edge, pixels.
const TARGET_PX: u32 = 512;

fn err(detail: impl Into<String>) -> String {
    detail.into()
}

fn vk_err(context: &str) -> impl Fn(vk::Result) -> String + '_ {
    move |e| format!("{context}: {e:?}")
}

/// The parameter block, byte-identical to the GLSL
/// `FluidParams` std140 layout in shaders/fluid.glsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct FluidParamsRaw {
    width: u32,
    height: u32,
    dt: f32,
    visc_a: f32,
    gravity: [f32; 4],
    surface_a: [f32; 4],
    surface_b: [f32; 4],
    surface_c: [f32; 4],
    emitter_count: u32,
    pad: [u32; 3],
    emitters: [[f32; 4]; 16],
    emitter_vel: [[f32; 4]; 16],
}

/// One host-visible, persistently mapped buffer.
struct GpuBuf {
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    ptr: *mut u8,
    size: usize,
}

impl GpuBuf {
    fn write_f32(&self, data: &[f32]) {
        assert_eq!(data.len() * 4, self.size, "GpuBuf::write_f32 size");
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr() as *const u8, self.ptr, self.size);
        }
    }

    fn write_u32(&self, data: &[u32]) {
        assert_eq!(data.len() * 4, self.size, "GpuBuf::write_u32 size");
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr() as *const u8, self.ptr, self.size);
        }
    }

    fn read_f32(&self, count: usize) -> Vec<f32> {
        assert_eq!(count * 4, self.size, "GpuBuf::read_f32 size");
        let mut out = vec![0.0f32; count];
        unsafe {
            std::ptr::copy_nonoverlapping(
                self.ptr as *const u8,
                out.as_mut_ptr() as *mut u8,
                self.size,
            );
        }
        out
    }
}

struct Args {
    spec_path: Option<String>,
    steps: u64,
    out_path: String,
    device_substr: String,
    control_off: bool,
    control_budget: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        spec_path: None,
        steps: 270,
        out_path: "fluid-frame.png".to_string(),
        device_substr: "A6000".to_string(),
        control_off: false,
        control_budget: false,
    };
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--spec" => {
                i += 1;
                args.spec_path = Some(
                    argv.get(i)
                        .ok_or_else(|| err("--spec needs a path"))?
                        .clone(),
                );
            }
            "--steps" => {
                i += 1;
                args.steps = argv
                    .get(i)
                    .ok_or_else(|| err("--steps needs a count"))?
                    .parse()
                    .map_err(|_| err("--steps count is not a number"))?;
            }
            "--out" => {
                i += 1;
                args.out_path = argv
                    .get(i)
                    .ok_or_else(|| err("--out needs a path"))?
                    .clone();
            }
            "--device" => {
                i += 1;
                args.device_substr = argv
                    .get(i)
                    .ok_or_else(|| err("--device needs a substring"))?
                    .clone();
            }
            "--control-off" => args.control_off = true,
            "--control-budget" => args.control_budget = true,
            other => return Err(err(format!("unknown argument {other}"))),
        }
        i += 1;
    }
    Ok(args)
}

fn load_spec(args: &Args) -> Result<FluidSpec, String> {
    match &args.spec_path {
        Some(path) => {
            let bytes = read_file(std::path::Path::new(path)).map_err(|e| e.to_string())?;
            serde_json::from_slice(&bytes).map_err(|e| err(format!("spec parse: {e}")))
        }
        None => Ok(FluidSpec::trial()),
    }
}

/// The budget control's spec: the trial scene with one
/// emitter disc blown up past the footprint budget.
fn over_budget_spec() -> FluidSpec {
    let mut spec = FluidSpec::trial();
    spec.emitters = vec![EmitterSpec {
        center: [48.0, 48.0],
        radius: 60.0,
        velocity: [10.0, 10.0],
        dye_rate: 5.0,
        rate_keys: vec![],
    }];
    spec
}

fn main() {
    let code = real_main();
    std::process::exit(code);
}

fn real_main() -> i32 {
    let args = match parse_args() {
        Ok(args) => args,
        Err(e) => {
            eprintln!("render3d-fluid: {e}");
            return 1;
        }
    };
    if args.control_budget {
        return match over_budget_spec().validate() {
            Err(FluidError::OverBudget {
                what,
                requested,
                budget,
            }) => {
                println!(
                    "{{\"control_budget\":\"TRIPPED\",\"what\":\"{what}\",\"requested\":{requested},\"budget\":{budget}}}"
                );
                0
            }
            other => {
                println!("{{\"control_budget\":\"NOT TRIPPED\",\"detail\":\"{other:?}\"}}");
                4
            }
        };
    }
    let mut spec = match load_spec(&args) {
        Ok(spec) => spec,
        Err(e) => {
            eprintln!("render3d-fluid: {e}");
            return 1;
        }
    };
    if args.control_off {
        spec.emitters.clear();
        spec.gravity = [0.0, 0.0];
    }
    // Validation + the masks come from the CPU reference
    // sim: one source of truth for spec legality and for
    // the solid/blocked layouts the shaders consume.
    let cpu_sim = match FluidSim::new(spec.clone()) {
        Ok(sim) => sim,
        Err(e) => {
            eprintln!("render3d-fluid: spec refused: {e}");
            return 1;
        }
    };
    match run(&args, &spec, &cpu_sim) {
        Ok(report) => {
            println!("{report}");
            0
        }
        Err(e) => {
            eprintln!("render3d-fluid: {e}");
            1
        }
    }
}

fn groups(n: u32) -> u32 {
    n.div_ceil(16)
}

#[allow(clippy::too_many_lines)]
fn run(args: &Args, spec: &FluidSpec, cpu_sim: &FluidSim) -> Result<String, String> {
    let (w, h) = (spec.width, spec.height);
    let cells = (w * h) as usize;
    let u_len = ((w + 1) * h) as usize;
    let v_len = (w * (h + 1)) as usize;

    let entry = unsafe { ash::Entry::load() }.map_err(|e| err(format!("ash load: {e}")))?;
    let app_info = vk::ApplicationInfo::default()
        .application_name(c"render3d-fluid")
        .api_version(vk::API_VERSION_1_2);
    let instance = unsafe {
        entry.create_instance(
            &vk::InstanceCreateInfo::default().application_info(&app_info),
            None,
        )
    }
    .map_err(vk_err("create_instance"))?;

    let pdevs = unsafe { instance.enumerate_physical_devices() }
        .map_err(vk_err("enumerate_physical_devices"))?;
    let mut chosen: Option<(vk::PhysicalDevice, String)> = None;
    for pdev in &pdevs {
        let props = unsafe { instance.get_physical_device_properties(*pdev) };
        let name = unsafe { CStr::from_ptr(props.device_name.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        eprintln!("render3d-fluid: physical device: {name}");
        if chosen.is_none() && name.contains(&args.device_substr) {
            chosen = Some((*pdev, name));
        }
    }
    let (pdev, device_name) = chosen.ok_or_else(|| {
        err(format!(
            "no physical device name contains {:?}",
            args.device_substr
        ))
    })?;
    eprintln!("render3d-fluid: selected device: {device_name}");

    let queue_families = unsafe { instance.get_physical_device_queue_family_properties(pdev) };
    let queue_family = queue_families
        .iter()
        .position(|q| {
            q.queue_flags
                .contains(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE)
        })
        .ok_or_else(|| err("no graphics+compute queue family"))? as u32;

    let queue_priorities = [1.0f32];
    let device = unsafe {
        instance.create_device(
            pdev,
            &vk::DeviceCreateInfo::default().queue_create_infos(&[
                vk::DeviceQueueCreateInfo::default()
                    .queue_family_index(queue_family)
                    .queue_priorities(&queue_priorities),
            ]),
            None,
        )
    }
    .map_err(vk_err("create_device"))?;
    let queue = unsafe { device.get_device_queue(queue_family, 0) };

    let mem_props = unsafe { instance.get_physical_device_memory_properties(pdev) };
    let find_mem = |type_bits: u32, flags: vk::MemoryPropertyFlags| -> Result<u32, String> {
        for i in 0..mem_props.memory_type_count {
            let ty = mem_props.memory_types[i as usize];
            if (type_bits >> i) & 1 == 1 && ty.property_flags.contains(flags) {
                return Ok(i);
            }
        }
        Err(err("no suitable memory type"))
    };

    let make_buf = |size: usize, usage: vk::BufferUsageFlags| -> Result<GpuBuf, String> {
        let buffer = unsafe {
            device.create_buffer(
                &vk::BufferCreateInfo::default()
                    .size(size as u64)
                    .usage(usage)
                    .sharing_mode(vk::SharingMode::EXCLUSIVE),
                None,
            )
        }
        .map_err(vk_err("create_buffer"))?;
        let req = unsafe { device.get_buffer_memory_requirements(buffer) };
        let mem_type = find_mem(
            req.memory_type_bits,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
        )?;
        let memory = unsafe {
            device.allocate_memory(
                &vk::MemoryAllocateInfo::default()
                    .allocation_size(req.size)
                    .memory_type_index(mem_type),
                None,
            )
        }
        .map_err(vk_err("allocate_memory"))?;
        unsafe { device.bind_buffer_memory(buffer, memory, 0) }
            .map_err(vk_err("bind_buffer_memory"))?;
        let ptr = unsafe { device.map_memory(memory, 0, req.size, vk::MemoryMapFlags::empty()) }
            .map_err(vk_err("map_memory"))? as *mut u8;
        Ok(GpuBuf {
            buffer,
            memory,
            ptr,
            size,
        })
    };

    let ssbo = vk::BufferUsageFlags::STORAGE_BUFFER
        | vk::BufferUsageFlags::TRANSFER_SRC
        | vk::BufferUsageFlags::TRANSFER_DST;
    let buf_u = make_buf(u_len * 4, ssbo)?;
    let buf_u2 = make_buf(u_len * 4, ssbo)?;
    let buf_us = make_buf(u_len * 4, ssbo)?;
    let buf_v = make_buf(v_len * 4, ssbo)?;
    let buf_v2 = make_buf(v_len * 4, ssbo)?;
    let buf_vs = make_buf(v_len * 4, ssbo)?;
    let buf_dye = make_buf(cells * 4, ssbo)?;
    let buf_dye2 = make_buf(cells * 4, ssbo)?;
    let buf_p = make_buf(cells * 4, ssbo)?;
    let buf_p2 = make_buf(cells * 4, ssbo)?;
    let buf_div = make_buf(cells * 4, ssbo)?;
    let buf_solid = make_buf(cells * 4, ssbo)?;
    let buf_ub = make_buf(u_len * 4, ssbo)?;
    let buf_vb = make_buf(v_len * 4, ssbo)?;
    let buf_params = make_buf(
        std::mem::size_of::<FluidParamsRaw>(),
        vk::BufferUsageFlags::UNIFORM_BUFFER,
    )?;

    let to_u32 = |mask: &[bool]| -> Vec<u32> { mask.iter().map(|&b| u32::from(b)).collect() };
    buf_solid.write_u32(&to_u32(cpu_sim.solid()));
    buf_ub.write_u32(&to_u32(cpu_sim.u_blocked()));
    buf_vb.write_u32(&to_u32(cpu_sim.v_blocked()));

    // Descriptor layouts: one compute layout (bindings
    // 0..=9 as declared in the shaders) and one surface
    // layout (0 = params, 1 = dye).
    let compute_bindings: Vec<vk::DescriptorSetLayoutBinding> = (0..=9u32)
        .map(|binding| {
            vk::DescriptorSetLayoutBinding::default()
                .binding(binding)
                .descriptor_type(if binding == 0 {
                    vk::DescriptorType::UNIFORM_BUFFER
                } else {
                    vk::DescriptorType::STORAGE_BUFFER
                })
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE)
        })
        .collect();
    let compute_layout = unsafe {
        device.create_descriptor_set_layout(
            &vk::DescriptorSetLayoutCreateInfo::default().bindings(&compute_bindings),
            None,
        )
    }
    .map_err(vk_err("create compute descriptor layout"))?;
    let surface_layout = unsafe {
        device.create_descriptor_set_layout(
            &vk::DescriptorSetLayoutCreateInfo::default().bindings(&[
                vk::DescriptorSetLayoutBinding::default()
                    .binding(0)
                    .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                    .descriptor_count(1)
                    .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT),
                vk::DescriptorSetLayoutBinding::default()
                    .binding(1)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .descriptor_count(1)
                    .stage_flags(vk::ShaderStageFlags::VERTEX),
            ]),
            None,
        )
    }
    .map_err(vk_err("create surface descriptor layout"))?;

    let pool = unsafe {
        device.create_descriptor_pool(
            &vk::DescriptorPoolCreateInfo::default()
                .pool_sizes(&[
                    vk::DescriptorPoolSize::default()
                        .ty(vk::DescriptorType::UNIFORM_BUFFER)
                        .descriptor_count(32),
                    vk::DescriptorPoolSize::default()
                        .ty(vk::DescriptorType::STORAGE_BUFFER)
                        .descriptor_count(256),
                ])
                .max_sets(32),
            None,
        )
    }
    .map_err(vk_err("create descriptor pool"))?;

    let alloc_set = |layout: vk::DescriptorSetLayout| -> Result<vk::DescriptorSet, String> {
        let sets = unsafe {
            device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(pool)
                    .set_layouts(&[layout]),
            )
        }
        .map_err(vk_err("allocate descriptor set"))?;
        Ok(sets[0])
    };
    let write_set = |set: vk::DescriptorSet, entries: &[(u32, &GpuBuf)]| {
        let infos: Vec<vk::DescriptorBufferInfo> = entries
            .iter()
            .map(|(_, buf)| {
                vk::DescriptorBufferInfo::default()
                    .buffer(buf.buffer)
                    .offset(0)
                    .range(vk::WHOLE_SIZE)
            })
            .collect();
        let writes: Vec<vk::WriteDescriptorSet> = entries
            .iter()
            .enumerate()
            .map(|(k, (binding, _))| {
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(*binding)
                    .descriptor_type(if *binding == 0 {
                        vk::DescriptorType::UNIFORM_BUFFER
                    } else {
                        vk::DescriptorType::STORAGE_BUFFER
                    })
                    .buffer_info(std::slice::from_ref(&infos[k]))
            })
            .collect();
        unsafe { device.update_descriptor_sets(&writes, &[]) };
    };

    // The descriptor sets, one per (stage, parity) as
    // laid out in the module plan.
    let set_force = alloc_set(compute_layout)?;
    write_set(
        set_force,
        &[
            (0, &buf_params),
            (1, &buf_u),
            (2, &buf_v),
            (3, &buf_dye),
            (7, &buf_ub),
            (8, &buf_vb),
            (9, &buf_solid),
        ],
    );
    let set_advect_vel = alloc_set(compute_layout)?;
    write_set(
        set_advect_vel,
        &[
            (0, &buf_params),
            (1, &buf_u),
            (2, &buf_u2),
            (3, &buf_v),
            (4, &buf_v2),
            (5, &buf_dye),
            (6, &buf_dye2),
            (7, &buf_ub),
            (8, &buf_vb),
            (9, &buf_solid),
        ],
    );
    let set_advect_dye = alloc_set(compute_layout)?;
    write_set(
        set_advect_dye,
        &[
            (0, &buf_params),
            (1, &buf_u2),
            (2, &buf_u),
            (3, &buf_v2),
            (4, &buf_v),
            (5, &buf_dye),
            (6, &buf_dye2),
            (7, &buf_ub),
            (8, &buf_vb),
            (9, &buf_solid),
        ],
    );
    // Diffuse sets: [field][current-is-B]. Field 0 = u,
    // field 1 = v. Src is the fixed source copy.
    let mut set_diffuse = [[vk::DescriptorSet::null(); 2]; 2];
    for (field, (src, a, b, blocked)) in [
        (&buf_us, &buf_u, &buf_u2, &buf_ub),
        (&buf_vs, &buf_v, &buf_v2, &buf_vb),
    ]
    .into_iter()
    .enumerate()
    {
        for (parity, (cur, out)) in [(a, b), (b, a)].into_iter().enumerate() {
            let set = alloc_set(compute_layout)?;
            write_set(
                set,
                &[(0, &buf_params), (1, src), (2, cur), (3, out), (7, blocked)],
            );
            set_diffuse[field][parity] = set;
        }
    }
    // Divergence sets by velocity parity (index 0 = A
    // buffers hold velocity, 1 = B buffers).
    let mut set_divergence = [vk::DescriptorSet::null(); 2];
    for (parity, (ub, vb)) in [(&buf_u, &buf_v), (&buf_u2, &buf_v2)]
        .into_iter()
        .enumerate()
    {
        let set = alloc_set(compute_layout)?;
        write_set(
            set,
            &[
                (0, &buf_params),
                (1, ub),
                (2, vb),
                (3, &buf_div),
                (4, &buf_p),
                (9, &buf_solid),
            ],
        );
        set_divergence[parity] = set;
    }
    // Pressure sets by pressure parity (0 = P in,
    // 1 = P2 in).
    let mut set_pressure = [vk::DescriptorSet::null(); 2];
    for (parity, (pin, pout)) in [(&buf_p, &buf_p2), (&buf_p2, &buf_p)]
        .into_iter()
        .enumerate()
    {
        let set = alloc_set(compute_layout)?;
        write_set(
            set,
            &[
                (0, &buf_params),
                (1, &buf_div),
                (2, pin),
                (3, pout),
                (9, &buf_solid),
            ],
        );
        set_pressure[parity] = set;
    }
    // Project sets: [velocity parity][pressure parity].
    let mut set_project = [[vk::DescriptorSet::null(); 2]; 2];
    for (vp, (ub, vb)) in [(&buf_u, &buf_v), (&buf_u2, &buf_v2)]
        .into_iter()
        .enumerate()
    {
        for (pp, pbuf) in [&buf_p, &buf_p2].into_iter().enumerate() {
            let set = alloc_set(compute_layout)?;
            write_set(
                set,
                &[
                    (0, &buf_params),
                    (1, ub),
                    (2, vb),
                    (3, pbuf),
                    (7, &buf_ub),
                    (8, &buf_vb),
                ],
            );
            set_project[vp][pp] = set;
        }
    }
    let set_surface = alloc_set(surface_layout)?;
    write_set(set_surface, &[(0, &buf_params), (1, &buf_dye)]);

    // Shader modules + pipelines.
    let shader_module = |bytes: &[u8]| -> Result<vk::ShaderModule, String> {
        let words = ash::util::read_spv(&mut Cursor::new(bytes))
            .map_err(|e| err(format!("read_spv: {e}")))?;
        unsafe {
            device.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None)
        }
        .map_err(vk_err("create_shader_module"))
    };
    let compute_layout_handle = unsafe {
        device.create_pipeline_layout(
            &vk::PipelineLayoutCreateInfo::default()
                .set_layouts(&[compute_layout])
                .push_constant_ranges(&[vk::PushConstantRange::default()
                    .stage_flags(vk::ShaderStageFlags::COMPUTE)
                    .offset(0)
                    .size(12)]),
            None,
        )
    }
    .map_err(vk_err("create compute pipeline layout"))?;
    let make_compute = |spv: &[u8]| -> Result<vk::Pipeline, String> {
        let module = shader_module(spv)?;
        let stage = vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::COMPUTE)
            .module(module)
            .name(c"main");
        let pipelines = unsafe {
            device.create_compute_pipelines(
                vk::PipelineCache::null(),
                &[vk::ComputePipelineCreateInfo::default()
                    .stage(stage)
                    .layout(compute_layout_handle)],
                None,
            )
        }
        .map_err(|(_, e)| format!("create_compute_pipelines: {e:?}"))?;
        unsafe { device.destroy_shader_module(module, None) };
        Ok(pipelines[0])
    };
    let pipe_force = make_compute(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/fluid_force.comp.spv"
    )))?;
    let pipe_advect = make_compute(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/fluid_advect.comp.spv"
    )))?;
    let pipe_diffuse = make_compute(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/fluid_diffuse.comp.spv"
    )))?;
    let pipe_divergence = make_compute(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/fluid_divergence.comp.spv"
    )))?;
    let pipe_pressure = make_compute(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/fluid_pressure.comp.spv"
    )))?;
    let pipe_project = make_compute(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/fluid_project.comp.spv"
    )))?;

    // Command pool, one reusable buffer, one fence.
    let cmd_pool = unsafe {
        device.create_command_pool(
            &vk::CommandPoolCreateInfo::default()
                .queue_family_index(queue_family)
                .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
            None,
        )
    }
    .map_err(vk_err("create command pool"))?;
    let cmd = unsafe {
        device.allocate_command_buffers(
            &vk::CommandBufferAllocateInfo::default()
                .command_pool(cmd_pool)
                .level(vk::CommandBufferLevel::PRIMARY)
                .command_buffer_count(1),
        )
    }
    .map_err(vk_err("allocate command buffer"))?[0];
    let fence = unsafe { device.create_fence(&vk::FenceCreateInfo::default(), None) }
        .map_err(vk_err("create fence"))?;

    let barrier =
        |cmd: vk::CommandBuffer, src: vk::PipelineStageFlags, dst: vk::PipelineStageFlags| {
            let memory_barrier = [vk::MemoryBarrier::default()
                .src_access_mask(
                    vk::AccessFlags::SHADER_WRITE
                        | vk::AccessFlags::SHADER_READ
                        | vk::AccessFlags::TRANSFER_WRITE,
                )
                .dst_access_mask(
                    vk::AccessFlags::SHADER_WRITE
                        | vk::AccessFlags::SHADER_READ
                        | vk::AccessFlags::TRANSFER_READ,
                )];
            unsafe {
                device.cmd_pipeline_barrier(
                    cmd,
                    src,
                    dst,
                    vk::DependencyFlags::empty(),
                    &memory_barrier,
                    &[],
                    &[],
                );
            }
        };
    let compute_stages = vk::PipelineStageFlags::COMPUTE_SHADER | vk::PipelineStageFlags::TRANSFER;

    let bind_compute = |cmd: vk::CommandBuffer, pipeline: vk::Pipeline, set: vk::DescriptorSet| unsafe {
        device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, pipeline);
        device.cmd_bind_descriptor_sets(
            cmd,
            vk::PipelineBindPoint::COMPUTE,
            compute_layout_handle,
            0,
            &[set],
            &[],
        );
    };
    let push3 = |cmd: vk::CommandBuffer, values: [u32; 3]| unsafe {
        device.cmd_push_constants(
            cmd,
            compute_layout_handle,
            vk::ShaderStageFlags::COMPUTE,
            0,
            bytemuck::cast_slice(&values),
        );
    };
    let dispatch = |cmd: vk::CommandBuffer, dom_x: u32, dom_y: u32| {
        unsafe { device.cmd_dispatch(cmd, groups(dom_x), groups(dom_y), 1) };
    };
    let copy_buf = |cmd: vk::CommandBuffer, src: &GpuBuf, dst: &GpuBuf, bytes: usize| {
        let region = [vk::BufferCopy::default().size(bytes as u64)];
        unsafe { device.cmd_copy_buffer(cmd, src.buffer, dst.buffer, &region) };
    };

    // The surface render path: render pass, target image,
    // geometry, graphics pipeline.
    let render_pass = unsafe {
        device.create_render_pass(
            &vk::RenderPassCreateInfo::default()
                .attachments(&[vk::AttachmentDescription::default()
                    .format(vk::Format::R8G8B8A8_UNORM)
                    .samples(vk::SampleCountFlags::TYPE_1)
                    .load_op(vk::AttachmentLoadOp::CLEAR)
                    .store_op(vk::AttachmentStoreOp::STORE)
                    .initial_layout(vk::ImageLayout::UNDEFINED)
                    .final_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)])
                .subpasses(&[vk::SubpassDescription::default()
                    .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
                    .color_attachments(&[vk::AttachmentReference::default()
                        .attachment(0)
                        .layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)])])
                .dependencies(&[vk::SubpassDependency::default()
                    .src_subpass(vk::SUBPASS_EXTERNAL)
                    .dst_subpass(0)
                    .src_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
                    .dst_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
                    .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)]),
            None,
        )
    }
    .map_err(vk_err("create render pass"))?;
    let image = unsafe {
        device.create_image(
            &vk::ImageCreateInfo::default()
                .image_type(vk::ImageType::TYPE_2D)
                .format(vk::Format::R8G8B8A8_UNORM)
                .extent(vk::Extent3D {
                    width: TARGET_PX,
                    height: TARGET_PX,
                    depth: 1,
                })
                .mip_levels(1)
                .array_layers(1)
                .samples(vk::SampleCountFlags::TYPE_1)
                .tiling(vk::ImageTiling::OPTIMAL)
                .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC)
                .initial_layout(vk::ImageLayout::UNDEFINED),
            None,
        )
    }
    .map_err(vk_err("create image"))?;
    let image_req = unsafe { device.get_image_memory_requirements(image) };
    let image_mem_type = find_mem(
        image_req.memory_type_bits,
        vk::MemoryPropertyFlags::DEVICE_LOCAL,
    )?;
    let image_memory = unsafe {
        device.allocate_memory(
            &vk::MemoryAllocateInfo::default()
                .allocation_size(image_req.size)
                .memory_type_index(image_mem_type),
            None,
        )
    }
    .map_err(vk_err("allocate image memory"))?;
    unsafe { device.bind_image_memory(image, image_memory, 0) }
        .map_err(vk_err("bind image memory"))?;
    let image_view = unsafe {
        device.create_image_view(
            &vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(vk::Format::R8G8B8A8_UNORM)
                .subresource_range(
                    vk::ImageSubresourceRange::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .level_count(1)
                        .layer_count(1),
                ),
            None,
        )
    }
    .map_err(vk_err("create image view"))?;
    let framebuffer = unsafe {
        device.create_framebuffer(
            &vk::FramebufferCreateInfo::default()
                .render_pass(render_pass)
                .attachments(&[image_view])
                .width(TARGET_PX)
                .height(TARGET_PX)
                .layers(1),
            None,
        )
    }
    .map_err(vk_err("create framebuffer"))?;

    let mut positions: Vec<f32> = Vec::with_capacity(((w + 1) * (h + 1) * 3) as usize);
    for gy in 0..=h {
        for gx in 0..=w {
            positions.extend_from_slice(&[gx as f32, gy as f32, 0.0]);
        }
    }
    let mut indices: Vec<u32> = Vec::with_capacity((w * h * 6) as usize);
    for cy in 0..h {
        for cx in 0..w {
            let a = cy * (w + 1) + cx;
            let (b, c) = (a + 1, a + w + 1);
            let d = c + 1;
            indices.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }
    let buf_vertices = make_buf(positions.len() * 4, vk::BufferUsageFlags::VERTEX_BUFFER)?;
    buf_vertices.write_f32(&positions);
    let buf_indices = make_buf(indices.len() * 4, vk::BufferUsageFlags::INDEX_BUFFER)?;
    buf_indices.write_u32(&indices);
    let buf_pixels = make_buf(
        (TARGET_PX * TARGET_PX * 4) as usize,
        vk::BufferUsageFlags::TRANSFER_DST,
    )?;

    let surface_layout_handle = unsafe {
        device.create_pipeline_layout(
            &vk::PipelineLayoutCreateInfo::default()
                .set_layouts(&[surface_layout])
                .push_constant_ranges(&[vk::PushConstantRange::default()
                    .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT)
                    .offset(0)
                    .size(80)]),
            None,
        )
    }
    .map_err(vk_err("create surface pipeline layout"))?;
    let vert_module = shader_module(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/fluid_surface.vert.spv"
    )))?;
    let frag_module = shader_module(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/fluid_surface.frag.spv"
    )))?;
    let pipe_surface = {
        let stages = [
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::VERTEX)
                .module(vert_module)
                .name(c"main"),
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::FRAGMENT)
                .module(frag_module)
                .name(c"main"),
        ];
        let binding = [vk::VertexInputBindingDescription::default()
            .binding(0)
            .stride(12)
            .input_rate(vk::VertexInputRate::VERTEX)];
        let attribute = [vk::VertexInputAttributeDescription::default()
            .binding(0)
            .location(0)
            .format(vk::Format::R32G32B32_SFLOAT)
            .offset(0)];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
            .vertex_binding_descriptions(&binding)
            .vertex_attribute_descriptions(&attribute);
        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
            .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = [vk::Viewport::default()
            .width(TARGET_PX as f32)
            .height(TARGET_PX as f32)
            .max_depth(1.0)];
        let scissor = [vk::Rect2D::default().extent(vk::Extent2D {
            width: TARGET_PX,
            height: TARGET_PX,
        })];
        let viewport_state = vk::PipelineViewportStateCreateInfo::default()
            .viewports(&viewport)
            .scissors(&scissor);
        let rasterization = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(vk::CullModeFlags::NONE)
            .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
            .line_width(1.0);
        let multisample = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let blend_attachment = [vk::PipelineColorBlendAttachmentState::default()
            .color_write_mask(vk::ColorComponentFlags::RGBA)];
        let color_blend =
            vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_attachment);
        let pipelines = unsafe {
            device.create_graphics_pipelines(
                vk::PipelineCache::null(),
                &[vk::GraphicsPipelineCreateInfo::default()
                    .stages(&stages)
                    .vertex_input_state(&vertex_input)
                    .input_assembly_state(&input_assembly)
                    .viewport_state(&viewport_state)
                    .rasterization_state(&rasterization)
                    .multisample_state(&multisample)
                    .color_blend_state(&color_blend)
                    .layout(surface_layout_handle)
                    .render_pass(render_pass)
                    .subpass(0)],
                None,
            )
        }
        .map_err(|(_, e)| format!("create_graphics_pipelines: {e:?}"))?;
        pipelines[0]
    };
    unsafe { device.destroy_shader_module(vert_module, None) };
    unsafe { device.destroy_shader_module(frag_module, None) };

    // ---- The simulation ----
    let started = Instant::now();
    let diffuse_active = spec.diffuse_iters > 0 && spec.viscosity > 0.0;
    let submit = |cmd: vk::CommandBuffer| -> Result<(), String> {
        let cmds = [cmd];
        let submits = [vk::SubmitInfo::default().command_buffers(&cmds)];
        unsafe { device.queue_submit(queue, &submits, fence) }.map_err(vk_err("queue_submit"))?;
        unsafe { device.wait_for_fences(&[fence], true, SUBMIT_TIMEOUT_NS) }
            .map_err(vk_err("wait_for_fences"))?;
        unsafe { device.reset_fences(&[fence]) }.map_err(vk_err("reset_fences"))?;
        Ok(())
    };

    for step in 0..args.steps {
        // Buffer parity is step-local: the canonical
        // buffers hold the state at every step boundary,
        // and the pressure pair is re-seeded by the
        // divergence stage each step.
        let mut p_in_p2 = false;
        // Per-step parameter write: emitter rates are a
        // function of step index, evaluated by the same
        // Rust code the CPU sim uses.
        let t = step as f32 * spec.dt;
        let mut raw = FluidParamsRaw {
            width: w,
            height: h,
            dt: spec.dt,
            visc_a: if spec.viscosity > 0.0 {
                spec.dt * spec.viscosity / (1.0 + 4.0 * spec.dt * spec.viscosity)
            } else {
                0.0
            },
            gravity: [spec.gravity[0], spec.gravity[1], 0.0, 0.0],
            surface_a: [
                spec.surface.tint[0],
                spec.surface.tint[1],
                spec.surface.tint[2],
                spec.surface.absorption,
            ],
            surface_b: [
                spec.surface.roughness,
                spec.surface.height_scale,
                spec.surface.background[0],
                spec.surface.background[1],
            ],
            surface_c: [spec.surface.background[2], 0.3838, 0.7219, 0.5757],
            emitter_count: spec.emitters.len() as u32,
            pad: [0; 3],
            emitters: [[0.0; 4]; 16],
            emitter_vel: [[0.0; 4]; 16],
        };
        for (k, emitter) in spec.emitters.iter().enumerate() {
            raw.emitters[k] = [
                emitter.center[0],
                emitter.center[1],
                emitter.radius,
                emitter.dye_rate,
            ];
            raw.emitter_vel[k] = [
                emitter.velocity[0],
                emitter.velocity[1],
                emitter.rate_at(t),
                0.0,
            ];
        }
        unsafe {
            std::ptr::copy_nonoverlapping(
                (&raw as *const FluidParamsRaw) as *const u8,
                buf_params.ptr,
                std::mem::size_of::<FluidParamsRaw>(),
            );
        }

        unsafe { device.reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty()) }
            .map_err(vk_err("reset command buffer"))?;
        unsafe {
            device.begin_command_buffer(
                cmd,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )
        }
        .map_err(vk_err("begin command buffer"))?;

        bind_compute(cmd, pipe_force, set_force);
        push3(cmd, [0, w + 1, h + 1]);
        dispatch(cmd, w + 1, h + 1);
        barrier(cmd, compute_stages, compute_stages);
        push3(cmd, [1, w + 1, h + 1]);
        dispatch(cmd, w + 1, h + 1);
        barrier(cmd, compute_stages, compute_stages);

        bind_compute(cmd, pipe_advect, set_advect_vel);
        push3(cmd, [0, w + 1, h]);
        dispatch(cmd, w + 1, h);
        push3(cmd, [1, w, h + 1]);
        dispatch(cmd, w, h + 1);
        barrier(cmd, compute_stages, compute_stages);
        bind_compute(cmd, pipe_advect, set_advect_dye);
        push3(cmd, [2, w, h]);
        dispatch(cmd, w, h);
        barrier(cmd, compute_stages, compute_stages);
        // Advection wrote the B buffers: velocity parity
        // for the stages that follow.
        let mut vel_in_b = true;

        if diffuse_active {
            copy_buf(cmd, &buf_u2, &buf_us, u_len * 4);
            copy_buf(cmd, &buf_v2, &buf_vs, v_len * 4);
            barrier(cmd, compute_stages, compute_stages);
            for _ in 0..spec.diffuse_iters {
                bind_compute(cmd, pipe_diffuse, set_diffuse[0][usize::from(vel_in_b)]);
                push3(cmd, [0, w + 1, h]);
                dispatch(cmd, w + 1, h);
                bind_compute(cmd, pipe_diffuse, set_diffuse[1][usize::from(vel_in_b)]);
                push3(cmd, [1, w, h + 1]);
                dispatch(cmd, w, h + 1);
                barrier(cmd, compute_stages, compute_stages);
                vel_in_b = !vel_in_b;
            }
        }

        if spec.project_iters > 0 {
            bind_compute(cmd, pipe_divergence, set_divergence[usize::from(vel_in_b)]);
            dispatch(cmd, w, h);
            barrier(cmd, compute_stages, compute_stages);
            for _ in 0..spec.project_iters {
                bind_compute(cmd, pipe_pressure, set_pressure[usize::from(p_in_p2)]);
                dispatch(cmd, w, h);
                barrier(cmd, compute_stages, compute_stages);
                p_in_p2 = !p_in_p2;
            }
            bind_compute(
                cmd,
                pipe_project,
                set_project[usize::from(vel_in_b)][usize::from(p_in_p2)],
            );
            dispatch(cmd, w + 1, h + 1);
            barrier(cmd, compute_stages, compute_stages);
        }

        if vel_in_b {
            copy_buf(cmd, &buf_u2, &buf_u, u_len * 4);
            copy_buf(cmd, &buf_v2, &buf_v, v_len * 4);
        }
        copy_buf(cmd, &buf_dye2, &buf_dye, cells * 4);
        barrier(cmd, compute_stages, compute_stages);

        unsafe { device.end_command_buffer(cmd) }.map_err(vk_err("end command buffer"))?;
        submit(cmd)?;
    }

    let u_gpu = buf_u.read_f32(u_len);
    let v_gpu = buf_v.read_f32(v_len);
    let dye_gpu = buf_dye.read_f32(cells);
    let state_hash = hash_fields(args.steps, &u_gpu, &v_gpu, &dye_gpu);
    let gpu_census = census_of(spec, cpu_sim.solid(), &u_gpu, &v_gpu, &dye_gpu);
    let fields_all_zero = u_gpu
        .iter()
        .chain(v_gpu.iter())
        .chain(dye_gpu.iter())
        .all(|&x| x == 0.0);

    // The CPU reference on the same spec, for the
    // cross-check census and max-abs field difference.
    let mut cpu = FluidSim::new(spec.clone()).map_err(|e| e.to_string())?;
    for _ in 0..args.steps {
        cpu.step();
    }
    let cpu_hash = cpu.state_hash();
    let cpu_census = cpu.census();
    let max_diff = |a: &[f32], b: &[f32]| -> f32 {
        a.iter()
            .zip(b.iter())
            .fold(0.0f32, |m, (x, y)| m.max((x - y).abs()))
    };
    let diff_u = max_diff(&u_gpu, cpu.u());
    let diff_v = max_diff(&v_gpu, cpu.v());
    let diff_dye = max_diff(&dye_gpu, cpu.dye());

    // ---- The surface render ----
    let view_proj = surface_view_proj(w, h);
    let camera = [
        w as f32 * 0.5,
        h as f32 * 0.5,
        (h as f32 * 0.5) / (20.0f32.to_radians()).tan(),
        1.0,
    ];
    let mut push_bytes = [0u8; 80];
    push_bytes[..64].copy_from_slice(bytemuck::cast_slice(&view_proj));
    push_bytes[64..].copy_from_slice(bytemuck::cast_slice(&camera));

    unsafe { device.reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty()) }
        .map_err(vk_err("reset command buffer (render)"))?;
    unsafe {
        device.begin_command_buffer(
            cmd,
            &vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
        )
    }
    .map_err(vk_err("begin command buffer (render)"))?;
    barrier(
        cmd,
        vk::PipelineStageFlags::COMPUTE_SHADER,
        vk::PipelineStageFlags::VERTEX_SHADER,
    );
    let clear = vk::ClearValue {
        color: vk::ClearColorValue {
            float32: [
                spec.surface.background[0],
                spec.surface.background[1],
                spec.surface.background[2],
                1.0,
            ],
        },
    };
    unsafe {
        device.cmd_begin_render_pass(
            cmd,
            &vk::RenderPassBeginInfo::default()
                .render_pass(render_pass)
                .framebuffer(framebuffer)
                .render_area(vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: vk::Extent2D {
                        width: TARGET_PX,
                        height: TARGET_PX,
                    },
                })
                .clear_values(&[clear]),
            vk::SubpassContents::INLINE,
        );
        device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipe_surface);
        device.cmd_bind_descriptor_sets(
            cmd,
            vk::PipelineBindPoint::GRAPHICS,
            surface_layout_handle,
            0,
            &[set_surface],
            &[],
        );
        device.cmd_bind_vertex_buffers(cmd, 0, &[buf_vertices.buffer], &[0]);
        device.cmd_bind_index_buffer(cmd, buf_indices.buffer, 0, vk::IndexType::UINT32);
        device.cmd_push_constants(
            cmd,
            surface_layout_handle,
            vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
            0,
            &push_bytes,
        );
        device.cmd_draw_indexed(cmd, indices.len() as u32, 1, 0, 0, 0);
        device.cmd_end_render_pass(cmd);
    }
    let image_region = [vk::BufferImageCopy::default()
        .image_subresource(
            vk::ImageSubresourceLayers::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .layer_count(1),
        )
        .image_extent(vk::Extent3D {
            width: TARGET_PX,
            height: TARGET_PX,
            depth: 1,
        })];
    unsafe {
        device.cmd_copy_image_to_buffer(
            cmd,
            image,
            vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
            buf_pixels.buffer,
            &image_region,
        );
        device
            .end_command_buffer(cmd)
            .map_err(vk_err("end render commands"))?;
    }
    submit(cmd)?;
    let seconds = started.elapsed().as_secs_f32();

    let pixels = {
        let mut out = vec![0u8; (TARGET_PX * TARGET_PX * 4) as usize];
        unsafe {
            std::ptr::copy_nonoverlapping(buf_pixels.ptr, out.as_mut_ptr(), out.len());
        }
        out
    };
    write_png(&args.out_path, &pixels)?;
    let png_bytes = read_file(std::path::Path::new(&args.out_path)).map_err(|e| e.to_string())?;
    let png_hash = {
        use sha2::Digest;
        let mut hasher = sha2::Sha256::new();
        hasher.update(&png_bytes);
        hex(&hasher.finalize())
    };

    // Teardown, reverse order of creation.
    unsafe {
        device.destroy_fence(fence, None);
        device.destroy_framebuffer(framebuffer, None);
        device.destroy_image_view(image_view, None);
        device.destroy_image(image, None);
        device.free_memory(image_memory, None);
        device.destroy_render_pass(render_pass, None);
        device.destroy_pipeline(pipe_surface, None);
        device.destroy_pipeline(pipe_project, None);
        device.destroy_pipeline(pipe_pressure, None);
        device.destroy_pipeline(pipe_divergence, None);
        device.destroy_pipeline(pipe_diffuse, None);
        device.destroy_pipeline(pipe_advect, None);
        device.destroy_pipeline(pipe_force, None);
        device.destroy_pipeline_layout(surface_layout_handle, None);
        device.destroy_pipeline_layout(compute_layout_handle, None);
        device.destroy_descriptor_pool(pool, None);
        device.destroy_descriptor_set_layout(surface_layout, None);
        device.destroy_descriptor_set_layout(compute_layout, None);
        device.destroy_command_pool(cmd_pool, None);
        for buf in [
            &buf_u,
            &buf_u2,
            &buf_us,
            &buf_v,
            &buf_v2,
            &buf_vs,
            &buf_dye,
            &buf_dye2,
            &buf_p,
            &buf_p2,
            &buf_div,
            &buf_solid,
            &buf_ub,
            &buf_vb,
            &buf_params,
            &buf_vertices,
            &buf_indices,
            &buf_pixels,
        ] {
            device.unmap_memory(buf.memory);
            device.destroy_buffer(buf.buffer, None);
            device.free_memory(buf.memory, None);
        }
        device.destroy_device(None);
        instance.destroy_instance(None);
    }

    Ok(format!(
        "{{\"device\":\"{device_name}\",\"steps\":{},\"state_hash\":\"{state_hash}\",\
         \"census\":{{\"dye_mass\":{},\"dye_max\":{},\"kinetic_energy\":{},\"max_divergence\":{}}},\
         \"cpu_state_hash\":\"{cpu_hash}\",\
         \"cpu_census\":{{\"dye_mass\":{},\"dye_max\":{},\"kinetic_energy\":{},\"max_divergence\":{}}},\
         \"cpu_gpu_max_abs_diff\":{{\"u\":{diff_u},\"v\":{diff_v},\"dye\":{diff_dye}}},\
         \"fields_all_zero\":{fields_all_zero},\
         \"png\":\"{}\",\"png_sha256\":\"{png_hash}\",\"seconds\":{seconds}}}",
        args.steps,
        gpu_census.dye_mass,
        gpu_census.dye_max,
        gpu_census.kinetic_energy,
        gpu_census.max_divergence,
        cpu_census.dye_mass,
        cpu_census.dye_max,
        cpu_census.kinetic_energy,
        cpu_census.max_divergence,
        args.out_path,
    ))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn write_png(path: &str, pixels: &[u8]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| err(format!("png create: {e}")))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), TARGET_PX, TARGET_PX);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .map_err(|e| err(format!("png header: {e}")))?;
    writer
        .write_image_data(pixels)
        .map_err(|e| err(format!("png data: {e}")))?;
    Ok(())
}

/// Perspective camera over the cross-section: eye on +z
/// at the distance that frames the grid height at a
/// 40-degree vertical field of view, looking at the
/// grid centre, +y up. Column-major, Vulkan clip
/// (y flipped, depth 0..1).
fn surface_view_proj(w: u32, h: u32) -> [f32; 16] {
    let dist = (h as f32 * 0.5) / (20.0f32.to_radians()).tan();
    let eye = [w as f32 * 0.5, h as f32 * 0.5, dist];
    let proj = perspective(40.0f32.to_radians(), 1.0, 1.0, 2000.0);
    let view = look_at(eye, [w as f32 * 0.5, h as f32 * 0.5, 0.0], [0.0, 1.0, 0.0]);
    mat4_mul(&proj, &view)
}

fn mat4_mul(a: &[f32; 16], b: &[f32; 16]) -> [f32; 16] {
    let mut out = [0.0f32; 16];
    for col in 0..4 {
        for row in 0..4 {
            out[col * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[col * 4 + k]).sum();
        }
    }
    out
}

fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> [f32; 16] {
    let f = 1.0 / (fov_y * 0.5).tan();
    let mut out = [0.0f32; 16];
    out[0] = f / aspect;
    out[5] = -f;
    out[10] = far / (near - far);
    out[11] = -1.0;
    out[14] = (near * far) / (near - far);
    out
}

fn look_at(eye: [f32; 3], center: [f32; 3], up: [f32; 3]) -> [f32; 16] {
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let norm = |a: [f32; 3]| {
        let len = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
        [a[0] / len, a[1] / len, a[2] / len]
    };
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let f = norm(sub(center, eye));
    let s = norm(cross(f, up));
    let u = cross(s, f);
    let mut out = [0.0f32; 16];
    out[0] = s[0];
    out[4] = s[1];
    out[8] = s[2];
    out[1] = u[0];
    out[5] = u[1];
    out[9] = u[2];
    out[2] = -f[0];
    out[6] = -f[1];
    out[10] = -f[2];
    out[12] = -dot(s, eye);
    out[13] = -dot(u, eye);
    out[14] = dot(f, eye);
    out[15] = 1.0;
    out
}
