//! The dot-filter trial driver: apply the chain to a
//! bench frame set, run the shimmer lint, or preview the
//! overlay panel.
//!
//! Usage:
//!   render3d-dotfilter apply --config C --frames DIR --out DIR
//!   render3d-dotfilter lint  --internal DIR --mat DIR --sky N --brick N
//!   render3d-dotfilter panel --config C --out PNG
//!
//! A frame set is a directory of `f%04d/` subdirectories,
//! each holding the bench's G-buffer PNGs (albedo,
//! normal, depth, diffdir, matidx) and a `meta.json`
//! (FrameMeta + camera), plus a set-level `set.json`
//! ({depth_min, depth_max, matidx_scale,
//! normal_space, diffdir_scale}). The shadow factor is
//! derived from Diffuse Direct / Diffuse Color, and
//! world positions are reconstructed
//! from depth + the per-frame camera, so the bench never
//! has to ship a position pass.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde::Deserialize;

use torogao_render3d::compare::{sha256_hex, write_png, Image};
use torogao_render3d::dotfilter::{
    apply, draw_overlay, internal_material, load_png_any, masked_changed_fraction, DotFilterConfig,
    FrameMeta, GBuffer,
};
use torogao_render3d::error::{read_file, RenderError};

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

#[derive(Deserialize)]
struct SetMeta {
    depth_min: f32,
    depth_max: f32,
    matidx_scale: f32,
    normal_space: String,
    /// The bench stores Diffuse Direct scaled by
    /// 1/diffdir_scale in its PNG; the loader undoes it.
    diffdir_scale: f32,
}

#[derive(Deserialize)]
struct FrameFile {
    shift_px: [f32; 2],
    camera_origin: [f32; 3],
    camera_right: [f32; 3],
    camera_up: [f32; 3],
    camera_forward: [f32; 3],
    fov_y_rad: f32,
}

fn load_gbuffer(dir: &Path, set: &SetMeta) -> Result<(GBuffer, FrameMeta), RenderError> {
    let meta_bytes = read_file(&dir.join("meta.json"))?;
    let frame: FrameFile = serde_json::from_slice(&meta_bytes)
        .map_err(|e| RenderError::Document(format!("frame meta: {e}")))?;

    let (w, h, ach, albedo_raw) = load_png_any(&dir.join("albedo.png"))?;
    if ach < 3 {
        return Err(RenderError::Document(
            "albedo must have >= 3 channels".into(),
        ));
    }
    let (_, _, nch, normal_raw) = load_png_any(&dir.join("normal.png"))?;
    if nch < 3 {
        return Err(RenderError::Document(
            "normal must have >= 3 channels".into(),
        ));
    }
    let (_, _, _, depth_raw) = load_png_any(&dir.join("depth.png"))?;
    let (_, _, dch, diffdir_raw) = load_png_any(&dir.join("diffdir.png"))?;
    if dch < 3 {
        return Err(RenderError::Document(
            "diffdir must have >= 3 channels".into(),
        ));
    }
    let (_, _, _, mat_raw) = load_png_any(&dir.join("matidx.png"))?;

    let n = (w * h) as usize;
    let mut albedo = vec![[0.0; 3]; n];
    let mut normal = vec![[0.0; 3]; n];
    let mut depth = vec![0.0; n];
    let mut shadow = vec![0.0; n];
    let mut material = vec![0_u8; n];
    for i in 0..n {
        albedo[i] = [
            albedo_raw[i * ach],
            albedo_raw[i * ach + 1],
            albedo_raw[i * ach + 2],
        ];
        let nv = [
            normal_raw[i * nch] * 2.0 - 1.0,
            normal_raw[i * nch + 1] * 2.0 - 1.0,
            normal_raw[i * nch + 2] * 2.0 - 1.0,
        ];
        normal[i] = if set.normal_space == "view" {
            // view (x right, y up, z toward viewer) ->
            // world: right*x + up*y - forward*z.
            [
                frame.camera_right[0] * nv[0] + frame.camera_up[0] * nv[1]
                    - frame.camera_forward[0] * nv[2],
                frame.camera_right[1] * nv[0] + frame.camera_up[1] * nv[1]
                    - frame.camera_forward[1] * nv[2],
                frame.camera_right[2] * nv[0] + frame.camera_up[2] * nv[1]
                    - frame.camera_forward[2] * nv[2],
            ]
        } else {
            nv
        };
        depth[i] = set.depth_min + depth_raw[i] * (set.depth_max - set.depth_min);
        // The bench shadow factor: how much direct light
        // actually arrived, per unit albedo. Where the
        // albedo is near black the ratio is meaningless;
        // the floor keeps it at "lit" instead of noise.
        let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let dd = luma([
            diffdir_raw[i * dch] * set.diffdir_scale,
            diffdir_raw[i * dch + 1] * set.diffdir_scale,
            diffdir_raw[i * dch + 2] * set.diffdir_scale,
        ]);
        let da = luma(albedo[i]).max(0.04);
        shadow[i] = (dd / da).clamp(0.0, 1.0);
        material[i] = (mat_raw[i] * set.matidx_scale).round().clamp(0.0, 255.0) as u8;
    }

    // Reconstruct world positions from depth + camera:
    // the Z pass holds view-space depth (perpendicular
    // distance), so the ray length is z / cos(theta).
    let aspect = w as f32 / h as f32;
    let tan_half = (frame.fov_y_rad * 0.5).tan();
    let mut position = vec![[0.0; 3]; n];
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let ndc_x = (2.0 * (x as f32 + 0.5) / w as f32 - 1.0) * aspect * tan_half;
            let ndc_y = (1.0 - 2.0 * (y as f32 + 0.5) / h as f32) * tan_half;
            let ray = [
                frame.camera_forward[0]
                    + frame.camera_right[0] * ndc_x
                    + frame.camera_up[0] * ndc_y,
                frame.camera_forward[1]
                    + frame.camera_right[1] * ndc_x
                    + frame.camera_up[1] * ndc_y,
                frame.camera_forward[2]
                    + frame.camera_right[2] * ndc_x
                    + frame.camera_up[2] * ndc_y,
            ];
            let len = (ray[0] * ray[0] + ray[1] * ray[1] + ray[2] * ray[2])
                .sqrt()
                .max(1e-6);
            let dist = depth[i] * len; // z-depth -> ray length (forward component is 1)
            position[i] = [
                frame.camera_origin[0] + ray[0] / len * dist,
                frame.camera_origin[1] + ray[1] / len * dist,
                frame.camera_origin[2] + ray[2] / len * dist,
            ];
        }
    }

    let gb = GBuffer::new(w, h, albedo, normal, depth, position, shadow, material)?;
    Ok((
        gb,
        FrameMeta {
            shift_px: frame.shift_px,
        },
    ))
}

fn frame_dirs(frames: &Path) -> Result<Vec<PathBuf>, RenderError> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let rd = std::fs::read_dir(frames).map_err(|e| RenderError::Io {
        path: frames.display().to_string(),
        detail: e.to_string(),
    })?;
    for entry in rd {
        let entry = entry.map_err(|e| RenderError::Io {
            path: frames.display().to_string(),
            detail: e.to_string(),
        })?;
        let p = entry.path();
        if p.is_dir() {
            dirs.push(p);
        }
    }
    dirs.sort();
    if dirs.is_empty() {
        return Err(RenderError::Document(format!(
            "no frame directories in {}",
            frames.display()
        )));
    }
    Ok(dirs)
}

fn run_apply(args: &[String]) -> Result<(), RenderError> {
    let cfg_path = arg_value(args, "--config").expect("--config");
    let frames = PathBuf::from(arg_value(args, "--frames").expect("--frames"));
    let out = PathBuf::from(arg_value(args, "--out").expect("--out"));
    let cfg = DotFilterConfig::from_json(&read_file(Path::new(&cfg_path))?)?;
    let set_bytes = read_file(&frames.join("set.json"))?;
    let set: SetMeta = serde_json::from_slice(&set_bytes)
        .map_err(|e| RenderError::Document(format!("set meta: {e}")))?;
    std::fs::create_dir_all(&out).map_err(|e| RenderError::Io {
        path: out.display().to_string(),
        detail: e.to_string(),
    })?;
    let internal_dir = out.join("internal");
    std::fs::create_dir_all(&internal_dir).map_err(|e| RenderError::Io {
        path: internal_dir.display().to_string(),
        detail: e.to_string(),
    })?;
    for dir in frame_dirs(&frames)? {
        let name = dir
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (gb, meta) = load_gbuffer(&dir, &set)?;
        let mat = internal_material(&gb, &cfg);
        let (internal, display) = apply(&gb, &cfg, &meta)?;
        write_png(&out.join(format!("{name}.png")), &display)?;
        write_png(&internal_dir.join(format!("{name}.png")), &internal)?;
        // Internal material mask as a grayscale PNG for
        // the lint.
        let mut mrgba = vec![0_u8; mat.len() * 4];
        for (i, m) in mat.iter().enumerate() {
            mrgba[i * 4] = *m;
            mrgba[i * 4 + 1] = *m;
            mrgba[i * 4 + 2] = *m;
            mrgba[i * 4 + 3] = 255;
        }
        let mimg = Image::new(internal.width, internal.height, mrgba)?;
        write_png(&internal_dir.join(format!("{name}.mat.png")), &mimg)?;
        let bytes = std::fs::read(out.join(format!("{name}.png"))).unwrap_or_default();
        println!("{name} sha256={}", sha256_hex(&bytes));
    }
    Ok(())
}

fn run_lint(args: &[String]) -> Result<(), RenderError> {
    let internal = PathBuf::from(arg_value(args, "--internal").expect("--internal"));
    let sky: u8 = arg_value(args, "--sky")
        .expect("--sky")
        .parse()
        .map_err(|_| RenderError::Document("--sky must be a material index".into()))?;
    let brick: u8 = arg_value(args, "--brick")
        .expect("--brick")
        .parse()
        .map_err(|_| RenderError::Document("--brick must be a material index".into()))?;
    let mut frames: Vec<PathBuf> = Vec::new();
    let rd = std::fs::read_dir(&internal).map_err(|e| RenderError::Io {
        path: internal.display().to_string(),
        detail: e.to_string(),
    })?;
    for entry in rd {
        let p = entry
            .map_err(|e| RenderError::Io {
                path: internal.display().to_string(),
                detail: e.to_string(),
            })?
            .path();
        if p.extension().map(|e| e == "png").unwrap_or(false)
            && !p
                .file_name()
                .map(|s| s.to_string_lossy().ends_with(".mat.png"))
                .unwrap_or(false)
        {
            frames.push(p);
        }
    }
    frames.sort();
    if frames.len() < 2 {
        return Err(RenderError::Document("lint needs >= 2 frames".into()));
    }
    let load = |p: &Path| torogao_render3d::compare::load_png(p);
    let mut prev = load(&frames[0])?;
    let mut prev_mat = load(&frames[0].with_extension("mat.png"))?;
    // Per-pair masks: the mask of the EARLIER frame of
    // each pair (the regions that were sky / brick then;
    // a pixel that stops being sky has left the region).
    let mask_for = |mat: &Image, idx: u8| -> Vec<bool> {
        (0..(mat.width * mat.height) as usize)
            .map(|i| mat.rgba[i * 4] == idx)
            .collect()
    };
    let mut sky_sum = 0.0;
    let mut brick_sum = 0.0;
    let mut sky_max = 0.0_f64;
    let mut brick_max = 0.0_f64;
    for f in &frames[1..] {
        let cur = load(f)?;
        let cur_mat = load(&f.with_extension("mat.png"))?;
        let s = masked_changed_fraction(&prev, &cur, &mask_for(&prev_mat, sky))?;
        let b = masked_changed_fraction(&prev, &cur, &mask_for(&prev_mat, brick))?;
        sky_sum += s;
        brick_sum += b;
        sky_max = sky_max.max(s);
        brick_max = brick_max.max(b);
        prev = cur;
        prev_mat = cur_mat;
    }
    let pairs = (frames.len() - 1) as f64;
    println!(
        "{{\"frames\":{},\"sky_mean\":{:.6},\"sky_max\":{:.6},\"brick_mean\":{:.6},\"brick_max\":{:.6}}}",
        frames.len(),
        sky_sum / pairs,
        sky_max,
        brick_sum / pairs,
        brick_max
    );
    Ok(())
}

fn run_panel(args: &[String]) -> Result<(), RenderError> {
    let cfg_path = arg_value(args, "--config").expect("--config");
    let out = PathBuf::from(arg_value(args, "--out").expect("--out"));
    let cfg = DotFilterConfig::from_json(&read_file(Path::new(&cfg_path))?)?;
    // A neutral sunset-ish gradient backdrop so the panel
    // preview reads in the trial's register.
    let (w, h) = (1920_u32, 1080_u32);
    let mut rgba = vec![0_u8; (w * h * 4) as usize];
    for y in 0..h {
        let t = y as f32 / h as f32;
        let top = [29.0, 20.0, 64.0];
        let bot = [255.0, 179.0, 107.0];
        for x in 0..w {
            let at = ((y * w + x) * 4) as usize;
            for ch in 0..3 {
                rgba[at + ch] = (top[ch] + (bot[ch] - top[ch]) * t) as u8;
            }
            rgba[at + 3] = 255;
        }
    }
    let mut img = Image::new(w, h, rgba)?;
    draw_overlay(&mut img, &cfg);
    write_png(&out, &img)?;
    println!("panel -> {}", out.display());
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let result = match args.get(1).map(|s| s.as_str()) {
        Some("apply") => run_apply(&args),
        Some("lint") => run_lint(&args),
        Some("panel") => run_panel(&args),
        _ => {
            eprintln!("usage: render3d-dotfilter <apply|lint|panel> ...");
            return ExitCode::FAILURE;
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("render3d-dotfilter: {e}");
            ExitCode::FAILURE
        }
    }
}
