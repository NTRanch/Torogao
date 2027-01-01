//! pose-stills — the stills half of the rig engine's
//! pose test (tools/rig-engine/pose_render.py), native:
//! apply a morph set to a gated artefact's GLB and
//! render the two face_stills-pattern stills (face
//! close-up, front full-body) through torogao-render3d's
//! Vulkan backend. No Blender, no .blend: the GLB is
//! the input of record.
//!
//! Usage: pose-stills <char.glb> <spec.json> <morphs.json>
//!        <outdir> <prefix>
//! morphs.json: [{"name": "Fac_Mth_Smile", "weight": 1.0}, ...]
//! Writes <outdir>/result.json (the same measurement
//! document pose-measure writes — filed BEFORE rendering,
//! as the oracle files it, so a wedged render cannot eat
//! the measurements) plus <prefix>_face.png and
//! <prefix>_front.png.
//!
//! Each shot renders TWICE and the twin hashes must
//! match before the PNG is written: the crate's
//! determinism witness, same as the other still bins.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use torogao_render3d::backend::vulkan::VulkanBackend;
use torogao_render3d::backend::{DrawFrame, RenderBackend, pack_scene};
use torogao_render3d::compare::{Image, sha256_hex, write_png};
use torogao_render3d::math::Mat4;
use torogao_render3d::model::load_model;
use torogao_render3d::setscene::plate_rig_scene;
use torogao_render3d::stills::{
    Shot, body_top, eye_height, face_shot, front_shot, parse_morphs, resolve_morphs, view_matrix,
    visible_meshes,
};

fn fail(msg: &str) -> ExitCode {
    eprintln!("pose-stills: {msg}");
    ExitCode::from(2)
}

fn render_shot(
    model: &torogao_render3d::model::Model,
    draw: &DrawFrame,
    shot: &Shot,
    fill_energy: f32,
    path: &Path,
) -> Result<String, String> {
    let mut scene = plate_rig_scene(view_matrix(shot.eye, shot.target).inverse());
    // The oracle's fill is 1.2; the plate rig carries
    // the arc's 1.1. Sun (3.0) and world (0.16, 0.15,
    // 0.19) already match pose_render.py.
    scene.fill.energy = fill_energy;
    scene.tan_half_x = shot.tan_half_x;
    scene.tan_half_y = shot.tan_half_y;
    let packed = pack_scene(model, &scene);
    let mut backend = VulkanBackend::new().map_err(|e| e.to_string())?;
    backend
        .upload_scene(&packed, shot.width, shot.height)
        .map_err(|e| e.to_string())?;
    let first = backend.render_frame(draw).map_err(|e| e.to_string())?;
    let second = backend.render_frame(draw).map_err(|e| e.to_string())?;
    let hash_a = sha256_hex(&first.rgba);
    let hash_b = sha256_hex(&second.rgba);
    if hash_a != hash_b {
        return Err(format!(
            "twin-render hashes differ for {}: determinism witness FAILED",
            path.display()
        ));
    }
    let image = Image::new(first.width, first.height, first.rgba).map_err(|e| e.to_string())?;
    write_png(path, &image).map_err(|e| e.to_string())?;
    Ok(hash_a)
}

fn run(args: &[String]) -> Result<(), String> {
    if args.len() != 5 {
        return Err(
            "usage: pose-stills <char.glb> <spec.json> <morphs.json> <outdir> <prefix>".to_string(),
        );
    }
    let (glb_path, spec_path, morphs_path) = (&args[0], &args[1], &args[2]);
    let outdir = PathBuf::from(&args[3]);
    let prefix = &args[4];

    let bytes = std::fs::read(glb_path).map_err(|e| format!("cannot read {glb_path}: {e}"))?;
    let model = load_model(&bytes).map_err(|e| format!("cannot parse {glb_path}: {e}"))?;
    let spec_text =
        std::fs::read_to_string(spec_path).map_err(|e| format!("cannot read {spec_path}: {e}"))?;
    let spec: serde_json::Value =
        serde_json::from_str(&spec_text).map_err(|e| format!("spec does not parse: {e}"))?;
    let eye_z = eye_height(&spec)?;
    let morphs_text = std::fs::read_to_string(morphs_path)
        .map_err(|e| format!("cannot read {morphs_path}: {e}"))?;
    let reqs = parse_morphs(&morphs_text)?;
    let resolved = resolve_morphs(&model, &reqs)?;
    for name in &resolved.missing {
        eprintln!(
            "pose-stills: morph {name} missing on the _Body mesh (measured 0.0, renders at rest)"
        );
    }

    std::fs::create_dir_all(&outdir).map_err(|e| format!("cannot create {outdir:?}: {e}"))?;
    // Measurements first, as the oracle files them.
    let result = serde_json::json!({"measured": resolved.measured});
    std::fs::write(
        outdir.join("result.json"),
        serde_json::to_string(&result).map_err(|e| format!("cannot serialize result: {e}"))?,
    )
    .map_err(|e| format!("cannot write result.json: {e}"))?;
    println!("MEASURE_JSON {result}");

    let visible = visible_meshes(&model);
    let hidden: Vec<&str> = model
        .meshes
        .iter()
        .zip(&visible)
        .filter(|(_, v)| !**v)
        .map(|(m, _)| m.name.as_str())
        .collect();
    if !hidden.is_empty() {
        println!("meshes hidden (OutfitEnd rule): {}", hidden.join(", "));
    }

    let draw = DrawFrame {
        jiggle_offsets: None,
        frame: 0,
        joint_matrices: (0..model.skin.joints.len())
            .map(|_| Mat4::IDENTITY.to_f32_cols())
            .collect(),
        mesh_weights: resolved.mesh_weights.clone(),
        visible_meshes: visible,
        include_set: false,
        toy_model: Mat4::IDENTITY,
    };

    let top = body_top(&model, &resolved.mesh_weights)?;
    println!("evaluated body top: {top:.6} m; eye height: {eye_z:.6} m");

    let face = face_shot(eye_z);
    let face_path = outdir.join(format!("{prefix}_face.png"));
    let hash = render_shot(&model, &draw, &face, 1.2, &face_path)?;
    println!(
        "SHOT face {}x{} eye={:?} target={:?} tan=({:.6},{:.6}) sha256={hash}",
        face.width, face.height, face.eye, face.target, face.tan_half_x, face.tan_half_y
    );
    println!("wrote {}", face_path.display());

    let front = front_shot(top);
    let front_path = outdir.join(format!("{prefix}_front.png"));
    let hash = render_shot(&model, &draw, &front, 1.2, &front_path)?;
    println!(
        "SHOT front {}x{} eye={:?} target={:?} tan=({:.6},{:.6}) sha256={hash}",
        front.width, front.height, front.eye, front.target, front.tan_half_x, front.tan_half_y
    );
    println!("wrote {}", front_path.display());
    println!("POSE-STILLS DONE");
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(detail) => fail(&detail),
    }
}
