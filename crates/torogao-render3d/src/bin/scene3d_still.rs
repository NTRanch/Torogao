//! Render one still of a scene-3d/1 scene through the
//! Vulkan backend: the composed interior (set pieces in
//! hierarchy), the staged character at her node's world
//! transform with her pose applied, the practical rig
//! (directional pair + point/spot locals) and the scene's
//! active named camera — the Phase-1 proof surface for
//! the scene runtime.
//!
//! Usage:
//!   scene3d-still --scene DOC --out DIR [--fixture DIR]
//!
//! `--fixture DIR` is the env-still toon fixture (a
//! manifest.json naming the character's toon textures);
//! with it the character shades by the toon contract,
//! graded by the scene's own warm_cool. Without it the
//! character renders on the legacy model — the set's
//! toon-bound pieces shade by the ramp either way.
//!
//! The frame renders TWICE and both SHA-256 hashes
//! print: the D-1397 determinism witness. A hash
//! mismatch fails the run.

use std::path::PathBuf;
use std::process::ExitCode;

use torogao_render3d::backend::RenderBackend;
use torogao_render3d::backend::vulkan::VulkanBackend;
use torogao_render3d::compare::{Image, sha256_hex, write_png};
use torogao_render3d::scene3d::load_scene3d;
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
    let scene_path = PathBuf::from(
        arg_value(&args, "--scene").ok_or("usage: scene3d-still --scene DOC --out DIR")?,
    );
    let out = PathBuf::from(arg_value(&args, "--out").ok_or("--out DIR is required")?);
    let fixture = arg_value(&args, "--fixture").map(PathBuf::from);

    let bytes = std::fs::read(&scene_path).map_err(|e| e.to_string())?;
    let base_dir = scene_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let loaded = load_scene3d(&bytes, &base_dir).map_err(|e| e.to_string())?;
    println!(
        "scene: {} ({} pieces, {} local lights, camera {:?})",
        loaded.scene_id,
        loaded.scene.pieces.len(),
        loaded.scene.local_lights.len(),
        loaded.active_camera
    );
    match &loaded.character {
        Some(character) => println!(
            "staged: {} ({} meshes, {} joints)",
            character.node_id,
            character.model.meshes.len(),
            character.joint_matrices.len()
        ),
        None => println!("staged: nobody (set-only scene)"),
    }

    let mut packed = loaded.pack();
    if let Some(fixture) = &fixture {
        let manifest: serde_json::Value = serde_json::from_slice(
            &std::fs::read(fixture.join("manifest.json")).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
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
                warm_cool: loaded.warm_cool,
                ..ToonSettings::default()
            },
        };
        toon.validate().map_err(|e| e.to_string())?;
        packed.toon = Some(toon);
        println!("toon fixture: attached (warm_cool {})", loaded.warm_cool);
    }

    let draw = loaded.draw_frame();
    let mut backend = VulkanBackend::new().map_err(|e| e.to_string())?;
    println!("backend: {}", backend.describe());
    backend
        .upload_scene(&packed, loaded.render_width, loaded.render_height)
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
    let png_path = out.join("scene3d.png");
    let image = Image::new(first.width, first.height, first.rgba).map_err(|e| e.to_string())?;
    write_png(&png_path, &image).map_err(|e| e.to_string())?;
    println!("wrote {}", png_path.display());
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(detail) => {
            eprintln!("scene3d-still: {detail}");
            ExitCode::FAILURE
        }
    }
}
