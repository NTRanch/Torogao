//! Contact-AO trial (review item B1): the two gates
//! of the ray-query AO extension, run as one binary.
//!
//! Modes:
//!   ao-trial --controls [--device SUBSTR]
//!       The planted control scenes through the
//!       standalone pass on the GPU, against the CPU
//!       reference: per-point occlusion from both
//!       integrators, the agreement bar (one ray's
//!       weight plus float slack, stated here and in
//!       the trial record BEFORE the run), and the
//!       qualitative controls — the floating box's
//!       underside must stay exactly 0 (an object
//!       beyond the radius gains no contact AO), the
//!       grounded underside must saturate.
//!   ao-trial --fixture DIR --out DIR [--sun right]
//!            [--device SUBSTR] [--expect-off SHA256]
//!            [--settings FILE]
//!       The G1 fixture gate: the same scene rendered
//!       with AO off (must hash to the pre-B1 baseline
//!       when --expect-off names it) and with AO on
//!       (twin-render identical), plus the off/on diff
//!       census — the contribution measured, nothing
//!       outside it moved.
//!
//! --settings FILE loads an AoSettings JSON block
//! (the parameter block as data); the default is the
//! enabled block at strength 1, radius 0.35 m,
//! bias 5 mm, 32 rays.

use std::path::PathBuf;
use std::process::ExitCode;

use torogao_render3d::backend::vulkan::VulkanBackend;
use torogao_render3d::backend::{DrawFrame, RenderBackend, pack_scene};
use torogao_render3d::compare::{Image, sha256_hex, write_png};
use torogao_render3d::contactao::{
    AoSettings, census, control_scene, occlusion_cpu,
};
use torogao_render3d::math::{Mat4, V3};
use torogao_render3d::model::load_model;
use torogao_render3d::setscene::{DirectionalLight, plate_rig_scene};
use torogao_render3d::toon::{ToonData, ToonImage, ToonSettings, ToonTextures};

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn backend_for(device: &Option<String>) -> Result<VulkanBackend, String> {
    match device {
        Some(substr) => VulkanBackend::new_on(substr),
        None => VulkanBackend::new(),
    }
    .map_err(|e| e.to_string())
}

fn load_settings(args: &[String]) -> Result<AoSettings, String> {
    match arg_value(args, "--settings") {
        Some(path) => {
            let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
            serde_json::from_slice(&bytes).map_err(|e| e.to_string())
        }
        None => Ok(AoSettings {
            enabled: true,
            ..AoSettings::default()
        }),
    }
}

fn run_controls(device: &Option<String>, settings: &AoSettings) -> Result<(), String> {
    let (triangles, points) = control_scene();
    let samples: Vec<([f32; 3], [f32; 3])> =
        points.iter().map(|p| (p.point, p.normal)).collect();
    let cpu: Vec<f32> = points
        .iter()
        .map(|p| occlusion_cpu(&triangles, p.point, p.normal, settings))
        .collect();
    let mut backend = backend_for(device)?;
    println!("backend: {}", backend.describe());
    let gpu = backend
        .ao_occlusion(&triangles, &samples, settings)
        .map_err(|e| e.to_string())?;
    // The agreement bar, stated before the run (and
    // in the trial record): one ray's weight plus
    // float slack — hardware traversal may split a
    // grazing hit the f64 reference calls the other
    // way; anything larger is a real divergence.
    let bar = 1.0 / settings.ray_count as f32 + 1e-4;
    println!("agreement bar: |gpu - cpu| <= {bar:.6} per point");
    let mut failures = 0;
    for (i, cp) in points.iter().enumerate() {
        let diff = (gpu[i] - cpu[i]).abs();
        let verdict = if diff <= bar { "PASS" } else { "FAIL" };
        if diff > bar {
            failures += 1;
        }
        println!(
            "{:>24}: cpu {:.4}  gpu {:.4}  |diff| {:.4}  {verdict}",
            cp.name, cpu[i], gpu[i], diff
        );
    }
    // Planted qualitative controls on the GPU side.
    let gpu_at = |name: &str| -> f32 {
        let i = points.iter().position(|p| p.name == name).expect("control point");
        gpu[i]
    };
    let floating = gpu_at("floating underside");
    if floating != 0.0 {
        println!("CONTROL FAIL: floating underside gained occlusion {floating}");
        failures += 1;
    }
    let open = gpu_at("open point above plane");
    if open != 0.0 {
        println!("CONTROL FAIL: open point gained occlusion {open}");
        failures += 1;
    }
    let grounded = gpu_at("grounded underside");
    if grounded < 0.95 {
        println!("CONTROL FAIL: grounded underside only {grounded}");
        failures += 1;
    }
    let c = census(&gpu);
    println!(
        "gpu census: {} points, mean {:.4}, max {:.4}, occluded {}",
        c.points, c.mean, c.max, c.occluded
    );
    if failures > 0 {
        return Err(format!("{failures} control failure(s)"));
    }
    println!("controls: ALL PASS");
    Ok(())
}

fn vec3(value: &serde_json::Value) -> [f64; 3] {
    let a = value.as_array().expect("manifest vector");
    [
        a[0].as_f64().expect("manifest vector x"),
        a[1].as_f64().expect("manifest vector y"),
        a[2].as_f64().expect("manifest vector z"),
    ]
}

fn vec3f(value: &serde_json::Value) -> [f32; 3] {
    let v = vec3(value);
    [v[0] as f32, v[1] as f32, v[2] as f32]
}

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

/// World -> camera view matrix (as toon-still).
fn view_matrix(eye: [f64; 3], target: [f64; 3], up: [f64; 3]) -> Mat4 {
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

struct FixtureRun {
    off_hash: String,
    on_hash: String,
    changed: usize,
    brightened_beyond: usize,
    max_brighten: i32,
    mean_luma_delta: f64,
}

fn run_fixture(
    args: &[String],
    settings: &AoSettings,
) -> Result<FixtureRun, String> {
    let fixture = PathBuf::from(
        arg_value(args, "--fixture").ok_or("usage: ao-trial --fixture DIR --out DIR")?,
    );
    let out = PathBuf::from(arg_value(args, "--out").ok_or("--out DIR is required")?);
    let sun_side = arg_value(args, "--sun").unwrap_or_else(|| "right".to_string());
    let device = arg_value(args, "--device");
    let manifest: serde_json::Value = serde_json::from_slice(
        &std::fs::read(fixture.join("manifest.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let glb_path = fixture.join(manifest["glb"].as_str().ok_or("manifest glb")?);
    let bytes = std::fs::read(&glb_path).map_err(|e| e.to_string())?;
    let model = load_model(&bytes).map_err(|e| e.to_string())?;
    let tex = |name: &str| -> Result<ToonImage, String> {
        let entry = &manifest["textures"][name];
        let file = entry["file"].as_str().ok_or("texture file")?;
        let width = entry["width"].as_u64().ok_or("texture width")? as u32;
        let height = entry["height"].as_u64().ok_or("texture height")? as u32;
        ToonImage::load_rgba(&fixture.join(file), width, height).map_err(|e| e.to_string())
    };
    let head = &manifest["head"];
    let toon = ToonData {
        textures: ToonTextures {
            packed: tex("packed")?,
            ramp: tex("ramp")?,
            face_sdf: tex("face_sdf")?,
            sphere: tex("sphere")?,
            params: None,
        },
        settings: ToonSettings {
            head_joint: head["joint_index"].as_i64().ok_or("head joint")? as i32,
            head_forward_local: vec3f(&head["forward_local"]),
            head_right_local: vec3f(&head["right_local"]),
            ..ToonSettings::default()
        },
    };
    toon.validate().map_err(|e| e.to_string())?;
    let camera = &manifest["camera_gltf"];
    let view = view_matrix(
        vec3(&camera["eye"]),
        vec3(&camera["target"]),
        vec3(&camera["up"]),
    );
    let mut scene = plate_rig_scene(view.inverse());
    let lights = &manifest["lights"];
    let sun_key = match sun_side.as_str() {
        "right" => "sun_to_light_gltf",
        "left" => "sun_left_to_light_gltf",
        _ => "sun_profile_to_light_gltf",
    };
    let sun = vec3(&lights[sun_key]);
    let fill = vec3(&lights["fill_to_light_gltf"]);
    let world = vec3(&lights["world"]);
    scene.sun = DirectionalLight {
        to_light: V3::new(sun[0], sun[1], sun[2]),
        energy: lights["sun_energy"].as_f64().ok_or("sun energy")? as f32,
    };
    scene.fill = DirectionalLight {
        to_light: V3::new(fill[0], fill[1], fill[2]),
        energy: lights["fill_energy"].as_f64().ok_or("fill energy")? as f32,
    };
    scene.world = [world[0] as f32, world[1] as f32, world[2] as f32];
    let width = manifest["render"]["width"].as_u64().ok_or("render width")? as u32;
    let height = manifest["render"]["height"].as_u64().ok_or("render height")? as u32;
    let identity = Mat4::from_rows([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]);
    let draw = DrawFrame {
        jiggle_offsets: None,
        frame: 0,
        joint_matrices: (0..model.skin.joints.len())
            .map(|_| identity.to_f32_cols())
            .collect(),
        mesh_weights: model
            .meshes
            .iter()
            .map(|m| m.default_weights.clone())
            .collect(),
        visible_meshes: vec![true; model.meshes.len()],
        include_set: false,
        toy_model: identity,
    };
    // -- AO off (fresh backend; the neutral frame) ----
    let mut packed_off = pack_scene(&model, &scene);
    packed_off.toon = Some(toon.clone());
    let off_rgba = {
        let mut backend = backend_for(&device)?;
        println!("backend (off): {}", backend.describe());
        backend
            .upload_scene(&packed_off, width, height)
            .map_err(|e| e.to_string())?;
        let frame = backend.render_frame(&draw).map_err(|e| e.to_string())?;
        frame.rgba
    };
    let off_hash = sha256_hex(&off_rgba);
    println!("ao off sha256: {off_hash}");
    // -- AO on (fresh backend; twin-rendered) ---------
    let mut packed_on = pack_scene(&model, &scene);
    packed_on.toon = Some(toon);
    packed_on.ao = *settings;
    let (on_rgba, on_hash, on_hash2) = {
        let mut backend = backend_for(&device)?;
        println!("backend (on): {}", backend.describe());
        backend
            .upload_scene(&packed_on, width, height)
            .map_err(|e| e.to_string())?;
        let first = backend.render_frame(&draw).map_err(|e| e.to_string())?;
        let second = backend.render_frame(&draw).map_err(|e| e.to_string())?;
        (
            first.rgba.clone(),
            sha256_hex(&first.rgba),
            sha256_hex(&second.rgba),
        )
    };
    println!("ao on  sha256: {on_hash}");
    println!("ao on  sha256 (twin): {on_hash2}");
    if on_hash != on_hash2 {
        return Err("AO-on twin-render hashes differ: determinism FAILED".to_string());
    }
    // -- Diff census ------------------------------------
    let mut changed = 0_usize;
    let mut brightened_beyond = 0_usize;
    let mut max_brighten = 0_i32;
    let mut luma_delta_sum = 0.0_f64;
    let pixels = (width * height) as usize;
    let mut heat = vec![0_u8; off_rgba.len()];
    for i in 0..pixels {
        let o = &off_rgba[i * 4..i * 4 + 4];
        let n = &on_rgba[i * 4..i * 4 + 4];
        if o != n {
            changed += 1;
        }
        let mut pixel_brighten = 0_i32;
        for c in 0..3 {
            let d = i32::from(n[c]) - i32::from(o[c]);
            if d > pixel_brighten {
                pixel_brighten = d;
            }
            let mag = (i32::from(o[c]) - i32::from(n[c])).abs();
            heat[i * 4 + c] = (mag * 4).min(255) as u8;
        }
        heat[i * 4 + 3] = 255;
        if pixel_brighten > max_brighten {
            max_brighten = pixel_brighten;
        }
        if pixel_brighten > 2 {
            brightened_beyond += 1;
        }
        let luma = |px: &[u8]| {
            0.2126 * f64::from(px[0]) + 0.7152 * f64::from(px[1]) + 0.0722 * f64::from(px[2])
        };
        luma_delta_sum += luma(n) - luma(o);
    }
    let mean_luma_delta = luma_delta_sum / pixels as f64;
    println!("diff census: {changed}/{pixels} pixels changed");
    println!(
        "brightened beyond +2: {brightened_beyond} pixels (max brighten {max_brighten})"
    );
    println!("mean luma delta: {mean_luma_delta:.4} (must be negative)");
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let write = |name: &str, rgba: Vec<u8>| -> Result<(), String> {
        let image = Image::new(width, height, rgba).map_err(|e| e.to_string())?;
        let path = out.join(name);
        write_png(&path, &image).map_err(|e| e.to_string())?;
        println!("wrote {}", path.display());
        Ok(())
    };
    write("ao_off.png", off_rgba)?;
    write("ao_on.png", on_rgba)?;
    write("ao_diff_x4.png", heat)?;
    Ok(FixtureRun {
        off_hash,
        on_hash,
        changed,
        brightened_beyond,
        max_brighten,
        mean_luma_delta,
    })
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let settings = load_settings(&args)?;
    settings.validate().map_err(|e| e.to_string())?;
    if args.iter().any(|a| a == "--controls") {
        let device = arg_value(&args, "--device");
        return run_controls(&device, &settings);
    }
    if args.iter().any(|a| a == "--fixture") {
        let run = run_fixture(&args, &settings)?;
        if let Some(expect) = arg_value(&args, "--expect-off") {
            if run.off_hash != expect {
                return Err(format!(
                    "AO-off hash {} != pre-B1 baseline {expect}: \
                     the neutral frame MOVED",
                    run.off_hash
                ));
            }
            println!("gate 1: AO-off frame == pre-B1 baseline: PASS");
        }
        if run.changed == 0 {
            return Err("AO-on frame is identical to AO-off: no contribution".to_string());
        }
        if run.mean_luma_delta >= 0.0 {
            return Err("AO-on frame did not darken on average".to_string());
        }
        println!("fixture gates: PASS");
        return Ok(());
    }
    Err("usage: ao-trial --controls | --fixture DIR --out DIR".to_string())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(detail) => {
            eprintln!("ao-trial: {detail}");
            ExitCode::FAILURE
        }
    }
}
