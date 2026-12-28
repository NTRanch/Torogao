//! Render one still of an env-set/1 environment through
//! the Vulkan backend: the set and a toon-contract figure
//! (the parity fixture's GLB at rest pose) in one frame,
//! under the environment document's own light record —
//! the one-volume-of-light proof surface for the factory
//! `environment` class's 3D profile.
//!
//! Usage:
//!   env-still --env DOC --fixture DIR --out DIR
//!             [--flat-set] [--empty]
//!
//! Modes: default renders the composite (set pieces on
//! the toon contract); `--flat-set` strips every piece's
//! toon binding, rendering the same document through the
//! legacy path (the unify gate's control); `--empty`
//! hides the figure (the room alone). The frame renders
//! TWICE and both SHA-256 hashes print: the D-1397
//! determinism witness.

use std::path::PathBuf;
use std::process::ExitCode;

use torogao_render3d::backend::vulkan::VulkanBackend;
use torogao_render3d::backend::{DrawFrame, RenderBackend, pack_scene};
use torogao_render3d::compare::{Image, sha256_hex, write_png};
use torogao_render3d::envset::load_env_scene;
use torogao_render3d::math::Mat4;
use torogao_render3d::model::load_model;
use torogao_render3d::toon::{ToonData, ToonImage, ToonSettings, ToonTextures};

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn vec3f(value: &serde_json::Value) -> [f32; 3] {
    let a = value.as_array().expect("manifest vector");
    [
        a[0].as_f64().expect("manifest vector x") as f32,
        a[1].as_f64().expect("manifest vector y") as f32,
        a[2].as_f64().expect("manifest vector z") as f32,
    ]
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let env_path = PathBuf::from(
        arg_value(&args, "--env").ok_or("usage: env-still --env DOC --fixture DIR --out DIR")?,
    );
    let fixture = PathBuf::from(arg_value(&args, "--fixture").ok_or("--fixture DIR is required")?);
    let out = PathBuf::from(arg_value(&args, "--out").ok_or("--out DIR is required")?);
    let flat_set = args.iter().any(|a| a == "--flat-set");
    let empty = args.iter().any(|a| a == "--empty");
    if flat_set && empty {
        return Err("--flat-set and --empty are separate runs".to_string());
    }

    let env_bytes = std::fs::read(&env_path).map_err(|e| e.to_string())?;
    let mut env = load_env_scene(&env_bytes).map_err(|e| e.to_string())?;
    println!("env: {} ({} pieces)", env.env_id, env.scene.pieces.len());
    if flat_set {
        for piece in &mut env.scene.pieces {
            piece.toon = None;
        }
        println!("mode: flat-set control (toon bindings stripped)");
    }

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
            // Gap-fix reconciliation: no per-ID table
            // authored for the fixture; None uploads the
            // renderer's default table, whose entries
            // reproduce the pre-gap-fix shading this
            // proof froze against (toon.rs, ToonTextures).
            params: None,
        },
        settings: ToonSettings {
            head_joint: head["joint_index"].as_i64().ok_or("head joint")? as i32,
            head_forward_local: vec3f(&head["forward_local"]),
            head_right_local: vec3f(&head["right_local"]),
            // The environment's light record grades the
            // whole frame, figure included — one rig.
            warm_cool: env.warm_cool,
            ..ToonSettings::default()
        },
    };
    toon.validate().map_err(|e| e.to_string())?;

    let mut packed = pack_scene(&model, &env.scene);
    packed.toon = Some(toon);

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
        visible_meshes: vec![!empty; model.meshes.len()],
        include_set: true,
        toy_model: identity,
    };

    let mut backend = VulkanBackend::new().map_err(|e| e.to_string())?;
    println!("backend: {}", backend.describe());
    backend
        .upload_scene(&packed, env.render_width, env.render_height)
        .map_err(|e| e.to_string())?;
    let first = backend.render_frame(&draw).map_err(|e| e.to_string())?;
    let second = backend.render_frame(&draw).map_err(|e| e.to_string())?;
    let hash_a = sha256_hex(&first.rgba);
    let hash_b = sha256_hex(&second.rgba);
    println!("render 1 sha256: {hash_a}");
    println!("render 2 sha256: {hash_b}");
    if hash_a != hash_b {
        return Err("twin-render hashes differ: determinism witness FAILED".to_string());
    }
    println!("twin-render determinism: IDENTICAL");
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let name = if flat_set {
        "engine_env_flat.png"
    } else if empty {
        "engine_env_empty.png"
    } else {
        "engine_env.png"
    };
    let png_path = out.join(name);
    let image = Image::new(first.width, first.height, first.rgba).map_err(|e| e.to_string())?;
    write_png(&png_path, &image).map_err(|e| e.to_string())?;
    println!("wrote {}", png_path.display());
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(detail) => {
            eprintln!("env-still: {detail}");
            ExitCode::FAILURE
        }
    }
}
