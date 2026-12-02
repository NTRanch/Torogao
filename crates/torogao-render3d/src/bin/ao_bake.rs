//! AO bake tool (review item B3): bake the B1
//! contact-AO estimator for one mesh of a model
//! against the whole model's geometry, in-tooling,
//! and write the baked texture + a bake manifest.
//! The raster runtime consumes the texture
//! unchanged; strength stays a shade-time uniform.
//!
//! Modes:
//!   ao-bake --controls [--device SUBSTR]
//!       The planted bake control: the B1 control
//!       scene as a UV-mapped mesh, baked on CPU and
//!       GPU. The grounded box's underside cells must
//!       saturate, the floating box's underside cells
//!       must stay exactly 0, and GPU must agree with
//!       CPU at every cell centre under the B1 bar
//!       (one ray's weight plus float slack).
//!   ao-bake --mesh GLB --out DIR [--mesh-index N]
//!           [--size 512] [--uv-set N] [--device SUBSTR]
//!           [--settings FILE]
//!       Bake mesh N (default 0) of the GLB against
//!       all of the model's triangles, in the named
//!       UV set. UV-set roles, per current practice
//!       (finish-programme-20261201/PRIMA-RECORD.md):
//!       set 0 is the paint projection (the default;
//!       the B1/B3 controls bake on it); set 1 is the
//!       authored lightmap ONLY on B3-era artefacts
//!       (authored there by render3d-lightmap-uv at
//!       its default --target-set 1) — on finished
//!       artefacts and pins, set 1 is the pin's toon
//!       data UV (quadrant-partitioned, multi-claim
//!       0.9124 as a lightmap on the Prima pin), NOT a
//!       lightmap, and a bake into it is not
//!       consumable; set 2 is the finish lightmap set
//!       (authored append-only by
//!       render3d-lightmap-uv --target-set 2).
//!
//!       Finish cross-check recipe (Cycles is the
//!       finish bake of record; this bin is the
//!       estimator cross-check on the shared set):
//!         render3d-lightmap-uv --in PIN.glb \
//!             --out PIN-uv2.glb --target-set 2 \
//!             --exclude Hair
//!         render3d-ao-bake --mesh PIN-uv2.glb \
//!             --out DIR --uv-set 2 [--size 512]
//!       The resulting bake binds as the material's
//!       occlusionTexture at texCoord 2.
//!       Gates: twin
//!       GPU bakes hash-identical (grid hash over the
//!       raw occlusion), and a deterministic subset
//!       of covered texels (every 37th) agrees with
//!       the CPU reference under the B1 bar. Writes
//!       ao_bake.png (ambient factor at strength 1)
//!       and bake-manifest.json.
//!
//! --settings FILE loads an AoSettings JSON block;
//! the default is the enabled block at strength 1,
//! radius 0.35 m, bias 5 mm, 32 rays (strength is
//! recorded in the manifest but not baked in — the
//! texture stores occlusion).

use std::path::PathBuf;
use std::process::ExitCode;

use torogao_render3d::aobake::{
    control_bake_mesh, control_cell_centre, covered_samples, factor_rgba, grid_hash, scatter,
    texel_grid, texel_grid_set,
};
use torogao_render3d::backend::RenderBackend;
use torogao_render3d::backend::vulkan::VulkanBackend;
use torogao_render3d::compare::{Image, sha256_hex, write_png};
use torogao_render3d::contactao::{AoSettings, Triangle, census, occlusion_cpu_batch};
use torogao_render3d::model::{Model, load_model};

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

fn bar(settings: &AoSettings) -> f32 {
    1.0 / settings.ray_count as f32 + 1e-4
}

fn run_controls(device: &Option<String>, settings: &AoSettings) -> Result<(), String> {
    let (mesh, triangles) = control_bake_mesh();
    let size = 256_u32;
    let grid = texel_grid(&mesh, size).map_err(|e| e.to_string())?;
    let (points, indices) = covered_samples(&grid);
    println!(
        "control grid: {size}x{size}, {} covered texels, {} multi-claimed",
        points.len(),
        grid.multi_claimed
    );
    let cpu_values = occlusion_cpu_batch(&triangles, &points, settings)
        .map_err(|e| e.to_string())?;
    let cpu = scatter(&grid, &indices, &cpu_values);
    let mut backend = backend_for(device)?;
    println!("backend: {}", backend.describe());
    let gpu_values = backend
        .ao_occlusion(&triangles, &points, settings)
        .map_err(|e| e.to_string())?;
    let gpu = scatter(&grid, &indices, &gpu_values);
    let bar = bar(settings);
    let mut failures = 0;
    // Planted expectations at the cell centres:
    // grounded underside cells 2, 3 saturate;
    // floating underside cells 14, 15 stay 0.
    for (k, expect) in [(2_usize, 1.0_f32), (3, 1.0), (14, 0.0), (15, 0.0)] {
        let texel = control_cell_centre(size, k);
        let (c, g) = (cpu[texel], gpu[texel]);
        let ok = c == expect && (g - expect).abs() <= bar && (g - c).abs() <= bar;
        if !ok {
            failures += 1;
        }
        println!(
            "cell {k:>2}: cpu {c:.4}  gpu {g:.4}  expect {expect:.1}  {}",
            if ok { "PASS" } else { "FAIL" }
        );
    }
    if gpu[control_cell_centre(size, 14)] != 0.0 || gpu[control_cell_centre(size, 15)] != 0.0 {
        println!("CONTROL FAIL: floating underside gained occlusion on the GPU bake");
        failures += 1;
    }
    // Agreement census over the whole grid.
    let mut max_diff = 0.0_f32;
    for i in 0..cpu.len() {
        let d = (gpu[i] - cpu[i]).abs();
        if d > max_diff {
            max_diff = d;
        }
    }
    println!("full-grid |gpu - cpu| max: {max_diff:.4} (bar {bar:.4} applies at cell centres)");
    let c = census(&gpu_values);
    println!(
        "gpu bake census: {} points, mean {:.4}, max {:.4}, occluded {}",
        c.points, c.mean, c.max, c.occluded
    );
    if failures > 0 {
        return Err(format!("{failures} bake control failure(s)"));
    }
    println!("bake controls: ALL PASS");
    Ok(())
}

fn model_triangles(model: &Model) -> Vec<Triangle> {
    let mut out = Vec::new();
    for mesh in &model.meshes {
        for tri in mesh.indices.chunks_exact(3) {
            out.push([
                mesh.positions[tri[0] as usize],
                mesh.positions[tri[1] as usize],
                mesh.positions[tri[2] as usize],
            ]);
        }
    }
    out
}

fn run_bake(args: &[String], settings: &AoSettings) -> Result<(), String> {
    let glb_path = PathBuf::from(
        arg_value(args, "--mesh").ok_or("usage: ao-bake --mesh GLB --out DIR")?,
    );
    let out = PathBuf::from(arg_value(args, "--out").ok_or("--out DIR is required")?);
    let mesh_index: usize = arg_value(args, "--mesh-index")
        .map(|v| v.parse().map_err(|e: std::num::ParseIntError| e.to_string()))
        .transpose()?
        .unwrap_or(0);
    let size: u32 = arg_value(args, "--size")
        .map(|v| v.parse().map_err(|e: std::num::ParseIntError| e.to_string()))
        .transpose()?
        .unwrap_or(512);
    let uv_set: usize = arg_value(args, "--uv-set")
        .map(|v| v.parse().map_err(|e: std::num::ParseIntError| e.to_string()))
        .transpose()?
        .unwrap_or(0);
    let device = arg_value(args, "--device");
    let bytes = std::fs::read(&glb_path).map_err(|e| e.to_string())?;
    let glb_hash = sha256_hex(&bytes);
    let model = load_model(&bytes).map_err(|e| e.to_string())?;
    let mesh = model
        .meshes
        .get(mesh_index)
        .ok_or_else(|| format!("mesh index {mesh_index} out of range"))?;
    let triangles = model_triangles(&model);
    println!(
        "model: {} meshes, {} triangles; baking mesh {mesh_index} ({}) at {size}x{size} in UV set {uv_set}",
        model.meshes.len(),
        triangles.len(),
        mesh.name
    );
    let grid = texel_grid_set(mesh, size, uv_set).map_err(|e| e.to_string())?;
    let (points, indices) = covered_samples(&grid);
    println!(
        "grid: {} covered texels ({} multi-claimed)",
        points.len(),
        grid.multi_claimed
    );
    let mut backend = backend_for(&device)?;
    println!("backend: {}", backend.describe());
    let bake_once = |backend: &mut VulkanBackend| -> Result<Vec<f32>, String> {
        let values = backend
            .ao_occlusion(&triangles, &points, settings)
            .map_err(|e| e.to_string())?;
        Ok(scatter(&grid, &indices, &values))
    };
    let gpu = bake_once(&mut backend)?;
    let gpu_twin = bake_once(&mut backend)?;
    let hash = grid_hash(&gpu);
    let twin_hash = grid_hash(&gpu_twin);
    println!("grid hash: {hash}");
    println!("grid hash (twin): {twin_hash}");
    if hash != twin_hash {
        return Err("twin GPU bakes differ: determinism FAILED".to_string());
    }
    // CPU cross-check on a deterministic subset.
    let subset: Vec<usize> = (0..points.len()).step_by(37).collect();
    let subset_points: Vec<([f32; 3], [f32; 3])> =
        subset.iter().map(|&k| points[k]).collect();
    let cpu_subset = occlusion_cpu_batch(&triangles, &subset_points, settings)
        .map_err(|e| e.to_string())?;
    let bar = bar(settings);
    let mut max_diff = 0.0_f32;
    let mut over = 0_usize;
    for (j, &k) in subset.iter().enumerate() {
        let d = (gpu[indices[k]] - cpu_subset[j]).abs();
        if d > max_diff {
            max_diff = d;
        }
        if d > bar {
            over += 1;
        }
    }
    println!(
        "cpu subset: {} texels, max |gpu - cpu| {max_diff:.4}, over bar {over} (bar {bar:.4})",
        subset.len()
    );
    if over > 0 {
        return Err(format!("{over} subset texels over the agreement bar"));
    }
    let covered_values: Vec<f32> = indices.iter().map(|&t| gpu[t]).collect();
    let c = census(&covered_values);
    println!(
        "bake census: {} texels, mean occlusion {:.4}, max {:.4}, occluded {}",
        c.points, c.mean, c.max, c.occluded
    );
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let rgba = factor_rgba(&grid, &gpu);
    let image = Image::new(size, size, rgba).map_err(|e| e.to_string())?;
    let png_path = out.join("ao_bake.png");
    write_png(&png_path, &image).map_err(|e| e.to_string())?;
    let png_hash = sha256_hex(&std::fs::read(&png_path).map_err(|e| e.to_string())?);
    println!("wrote {} (sha256 {png_hash})", png_path.display());
    let manifest = serde_json::json!({
        "format": "render3d-ao-bake/1",
        "glb": glb_path.display().to_string(),
        "glb_sha256": glb_hash,
        "mesh_index": mesh_index,
        "mesh_name": mesh.name,
        "uv_set": uv_set,
        "occluder_triangles": triangles.len(),
        "size": size,
        "settings": {
            "strength": settings.strength,
            "radius_m": settings.radius_m,
            "bias_m": settings.bias_m,
            "ray_count": settings.ray_count,
        },
        "covered_texels": points.len(),
        "multi_claimed_texels": grid.multi_claimed,
        "census": {
            "mean_occlusion": c.mean,
            "max_occlusion": c.max,
            "occluded_texels": c.occluded,
        },
        "grid_hash": hash,
        "png_sha256": png_hash,
        "cpu_subset": {
            "texels": subset.len(),
            "max_abs_diff": max_diff,
            "bar": bar,
        },
        "backend": backend.describe(),
    });
    let manifest_path = out.join("bake-manifest.json");
    std::fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    println!("wrote {}", manifest_path.display());
    println!("bake gates: PASS");
    Ok(())
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let settings = load_settings(&args)?;
    settings.validate().map_err(|e| e.to_string())?;
    if args.iter().any(|a| a == "--controls") {
        let device = arg_value(&args, "--device");
        return run_controls(&device, &settings);
    }
    if args.iter().any(|a| a == "--mesh") {
        return run_bake(&args, &settings);
    }
    Err("usage: ao-bake --controls | --mesh GLB --out DIR".to_string())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(detail) => {
            eprintln!("ao-bake: {detail}");
            ExitCode::FAILURE
        }
    }
}
