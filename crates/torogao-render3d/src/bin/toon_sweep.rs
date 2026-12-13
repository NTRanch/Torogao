//! AP-13 Z-16 sweep renderer: renders the toon
//! fixture of record (the rung-8 bundle-full: Prima
//! retrofit GLB + contract textures) under a key-light
//! azimuth sweep — 8 positions over 270 degrees — in
//! three modes:
//!
//!   --mode fixture   the fixture's own authored
//!                    textures (the un-kitted estate
//!                    render of record)
//!   --mode kit       the AP-13 kit (crate::toon_kit)
//!                    assembled around the fixture's
//!                    packed lightmap, outline flags
//!                    applied per-vertex by material ID
//!   --mode legacy    no toon data (the pre-toon
//!                    shading path)
//!
//! Kit mode accepts --ablate ramp|sphere|sdf|outline
//! to neutralise exactly one kit class.
//!
//! Every frame renders TWICE and the twin SHA-256
//! hashes must match (the D-1397 witness) or the run
//! fails. Usage:
//!   toon-sweep --fixture DIR --out DIR --mode MODE
//!              [--ablate CLASS] [--azimuths N]

use std::path::PathBuf;
use std::process::ExitCode;

use torogao_render3d::backend::vulkan::VulkanBackend;
use torogao_render3d::backend::{DrawFrame, RenderBackend, pack_scene};
use torogao_render3d::compare::{Image, sha256_hex, write_png};
use torogao_render3d::math::{Mat4, V3};
use torogao_render3d::model::{Model, load_model};
use torogao_render3d::setscene::{DirectionalLight, plate_rig_scene};
use torogao_render3d::toon::{ToonData, ToonImage, ToonSettings, ToonTextures};
use torogao_render3d::toon_kit::{KitClass, KitSpec, build_kit};

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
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

/// World -> camera view matrix (glTF space).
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

/// Rotate a to-light direction around the glTF up
/// axis (Y) by `degrees`.
fn rotate_y(v: [f64; 3], degrees: f64) -> [f64; 3] {
    let r = degrees.to_radians();
    let (s, c) = (r.sin(), r.cos());
    [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c]
}

/// Scale each vertex's COLOR_0 alpha (the outline
/// width channel) by the kit flag of the material ID
/// its packed-lightmap texel carries.
fn apply_outline_flags(model: &mut Model, packed: &ToonImage, kit: &torogao_render3d::toon_kit::ToonKit) {
    for mesh in &mut model.meshes {
        for (i, uv) in mesh.texcoord1.iter().enumerate() {
            let x = ((uv[0].clamp(0.0, 0.999) * packed.width as f32) as u32).min(packed.width - 1);
            let y = ((uv[1].clamp(0.0, 0.999) * packed.height as f32) as u32).min(packed.height - 1);
            let id = packed.material_id_at(x, y);
            if let Ok(flag) = kit.outline_flag(id) {
                if i < mesh.color0.len() {
                    mesh.color0[i][3] *= flag;
                }
            }
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let fixture = PathBuf::from(arg_value(&args, "--fixture").ok_or("--fixture DIR required")?);
    let out = PathBuf::from(arg_value(&args, "--out").ok_or("--out DIR required")?);
    let mode = arg_value(&args, "--mode").ok_or("--mode fixture|kit|legacy required")?;
    if mode != "fixture" && mode != "kit" && mode != "legacy" {
        return Err(format!("unknown mode {mode:?}"));
    }
    let ablate = arg_value(&args, "--ablate");
    let azimuth_count: usize = arg_value(&args, "--azimuths")
        .map(|v| v.parse().map_err(|e| format!("--azimuths: {e}")))
        .transpose()?
        .unwrap_or(8);
    if azimuth_count == 0 || azimuth_count > 64 {
        return Err("--azimuths outside 1..=64".to_string());
    }
    let manifest: serde_json::Value = serde_json::from_slice(
        &std::fs::read(fixture.join("manifest.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let glb_path = fixture.join(manifest["glb"].as_str().ok_or("manifest glb")?);
    let bytes = std::fs::read(&glb_path).map_err(|e| e.to_string())?;
    let mut model = load_model(&bytes).map_err(|e| e.to_string())?;
    let tex = |name: &str| -> Result<ToonImage, String> {
        let entry = &manifest["textures"][name];
        ToonImage::load_rgba(
            &fixture.join(entry["file"].as_str().ok_or("texture file")?),
            entry["width"].as_u64().ok_or("texture width")? as u32,
            entry["height"].as_u64().ok_or("texture height")? as u32,
        )
        .map_err(|e| e.to_string())
    };
    let packed_tex = tex("packed")?;
    let head = &manifest["head"];
    let settings = ToonSettings {
        head_joint: head["joint_index"].as_i64().ok_or("head joint")? as i32,
        head_forward_local: vec3f(&head["forward_local"]),
        head_right_local: vec3f(&head["right_local"]),
        ..ToonSettings::default()
    };
    let toon: Option<ToonData> = match mode.as_str() {
        "legacy" => None,
        "fixture" => Some(ToonData {
            textures: ToonTextures {
                packed: packed_tex.clone(),
                ramp: tex("ramp")?,
                face_sdf: tex("face_sdf")?,
                sphere: tex("sphere")?,
                params: None,
            },
            settings,
        }),
        _ => {
            let mut kit = build_kit(&KitSpec::default()).map_err(|e| e.to_string())?;
            if let Some(class) = &ablate {
                let class = match class.as_str() {
                    "ramp" => KitClass::RampLut,
                    "sphere" => KitClass::SphereMap,
                    "sdf" => KitClass::FaceSdf,
                    "outline" => KitClass::OutlineFlags,
                    other => return Err(format!("unknown ablation class {other:?}")),
                };
                kit = kit.ablated(class).map_err(|e| e.to_string())?;
            }
            apply_outline_flags(&mut model, &packed_tex, &kit);
            Some(ToonData {
                textures: kit.textures(packed_tex.clone(), None),
                settings,
            })
        }
    };
    if let Some(t) = &toon {
        t.validate().map_err(|e| e.to_string())?;
    }
    let camera = &manifest["camera_gltf"];
    let view = view_matrix(vec3(&camera["eye"]), vec3(&camera["target"]), vec3(&camera["up"]));
    let lights = &manifest["lights"];
    let sun_base = vec3(&lights["sun_to_light_gltf"]);
    let fill = vec3(&lights["fill_to_light_gltf"]);
    let world = vec3(&lights["world"]);
    let width = manifest["render"]["width"].as_u64().ok_or("render width")? as u32;
    let height = manifest["render"]["height"].as_u64().ok_or("render height")? as u32;
    let identity = Mat4::from_rows([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]);
    let draw = DrawFrame {
        frame: 0,
        joint_matrices: (0..model.skin.joints.len()).map(|_| identity.to_f32_cols()).collect(),
        mesh_weights: model.meshes.iter().map(|m| m.default_weights.clone()).collect(),
        visible_meshes: vec![true; model.meshes.len()],
        include_set: false,
        toy_model: identity,
    };
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let tag = match &ablate {
        Some(class) => format!("{mode}_ablate-{class}"),
        None => mode.clone(),
    };
    for i in 0..azimuth_count {
        let degrees = if azimuth_count == 1 {
            0.0
        } else {
            270.0 * (i as f64) / ((azimuth_count - 1) as f64)
        };
        let sun = rotate_y(sun_base, degrees);
        let mut scene = plate_rig_scene(view.inverse());
        scene.sun = DirectionalLight {
            to_light: V3::new(sun[0], sun[1], sun[2]),
            energy: lights["sun_energy"].as_f64().ok_or("sun energy")? as f32,
        };
        scene.fill = DirectionalLight {
            to_light: V3::new(fill[0], fill[1], fill[2]),
            energy: lights["fill_energy"].as_f64().ok_or("fill energy")? as f32,
        };
        scene.world = [world[0] as f32, world[1] as f32, world[2] as f32];
        let mut packed = pack_scene(&model, &scene);
        packed.toon = toon.clone();
        let mut backend = VulkanBackend::new().map_err(|e| e.to_string())?;
        backend.upload_scene(&packed, width, height).map_err(|e| e.to_string())?;
        let first = backend.render_frame(&draw).map_err(|e| e.to_string())?;
        let second = backend.render_frame(&draw).map_err(|e| e.to_string())?;
        let hash_a = sha256_hex(&first.rgba);
        let hash_b = sha256_hex(&second.rgba);
        if hash_a != hash_b {
            return Err(format!("twin-render hashes differ at azimuth {degrees}: determinism FAILED"));
        }
        let png_path = out.join(format!("{tag}_az{degrees:05.1}.png"));
        let image = Image::new(first.width, first.height, first.rgba).map_err(|e| e.to_string())?;
        write_png(&png_path, &image).map_err(|e| e.to_string())?;
        println!("{tag} az={degrees:.1} sha256={hash_a} file={}", png_path.display());
    }
    println!("twin-render determinism: IDENTICAL across {azimuth_count} azimuth(s)");
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(detail) => {
            eprintln!("toon-sweep: {detail}");
            ExitCode::FAILURE
        }
    }
}
