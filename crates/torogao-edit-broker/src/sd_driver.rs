//! torogao-edit-sd-driver — the sd.cpp engine seat behind the
//! edit broker's contract (torogao-native parity Lane H,
//! 2026-11-30).
//!
//! This binary is the drop-in driver the broker spawns per job
//! in place of `edit-local.py`. It accepts exactly the argv the
//! broker's [`torogao_edit_broker::edit_argv`] builds —
//! `edit <canvas.png> <prompt.txt> <prefix> [--turbo]
//! [--seed N] [--mask <mask.png> | --auto-mask]
//! [--feather PX] [--mask-threshold T] [--mask-dilate PX]` —
//! and produces exactly the artefacts the broker collects:
//! `<prefix>_00001_.png` (the raw edit), plus
//! `<prefix>_comp.png` and `<prefix>_mask.png` when compositing
//! is requested. Callers of the broker keep their contract;
//! only the engine seat changes.
//!
//! The seat is the estate's pinned sd.cpp fork (commit
//! dee497f, CUDA build) driving `sd-cli` as a subprocess per
//! edit — the Blender pattern: an external engine under
//! torogao custody of definitions, invocation, and outputs.
//! There is no server and nothing to stop: each run loads the
//! estate's Qwen-Image-2.1 files (FP8 DiT, int8-convrot
//! Qwen3-VL conditioner, 2.1 VAE — all loaded natively, no
//! conversion), edits, and exits.
//!
//! Configurations mirror the broker's contract: `faithful`
//! (default; no LoRA, 20 steps, cfg 4.0, euler — the
//! chain-safe default of record) and `--turbo` (the chatrlabs
//! omni-turbo LoRA through sd.cpp's generic LoRA machinery,
//! 8 steps, cfg 1.0, labelled NOT chain-safe). `--omni` is
//! refused by name, as at the broker: the Omni LoRA's proof
//! verdict (primo-local-edit-route RECORD.md, 2026-11-27) is
//! that it re-composes the frame instead of editing it. The
//! refusal is the behaviour; there is no omni code path here.
//!
//! Compositing is a port of edit-local.py's driver-side
//! compositing, semantics unchanged: the edit is blended onto
//! the canvas under a feathered mask (explicit, or derived
//! from the canvas/edit diff with `--auto-mask`); the
//! feathered alpha is hard-zeroed below 1/255, so outside the
//! mask the delivered frame is the canvas's pixels EXACTLY,
//! and the driver proves it on every run — the outside-region
//! max abs diff is computed and the run fails if it is not 0.
//! One named approximation: PIL's `GaussianBlur(radius)` and
//! the `image` crate's gaussian `blur(sigma)` are not the
//! same kernel, so the feather ramp's exact profile differs
//! from the Python driver's by sub-pixel amounts. The
//! outside-identity guarantee does not depend on the kernel
//! (it comes from the hard zero), and the region core is
//! saturated to full alpha by the same core gain (×2, clipped)
//! the Python driver uses.
//!
//! Environment (all optional; the defaults are primo's estate
//! paths of record):
//!
//! - `TOROGAO_EDIT_SD_CLI` — the sd-cli binary. Default:
//!   `~/.local/share/pax/tg-parity-qwen-20261130/src/build-cuda/bin/sd-cli`.
//! - `TOROGAO_EDIT_SD_OUTPUT_DIR` — where artefacts land.
//!   The broker sets this to its own `--output-dir` when it
//!   spawns the driver natively. Default: `output/` beside
//!   this binary.
//! - `TOROGAO_EDIT_MODEL_DIR` — the ComfyUI model tree the
//!   estate files live in. Default: `~/ComfyUI/models`, with
//!   `diffusion_models/`, `text_encoders/`, `vae/`, `loras/`
//!   beneath it, as on primo.
//! - `TOROGAO_EDIT_SD_GPU` — the A6000's index under
//!   `CUDA_DEVICE_ORDER=PCI_BUS_ID`, passed to sd-cli as
//!   `CUDA_VISIBLE_DEVICES`. Default `1` (primo: the A6000 is
//!   PCI 04:00.0; the 4070 Laptop cannot hold this stack).
//!   Set to the empty string to leave device selection to
//!   sd.cpp's auto-fit.
//!
//! Licence fence: the turbo LoRA is a Qwen-Image-2.1
//! derivative under the Qwen Research License Agreement —
//! non-commercial research / internal use only; nothing
//! produced with it is redistributed, shipped, or monetised.
//! The same fence covers the base stack's use here.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

use image::{DynamicImage, GrayImage, ImageBuffer, Luma, RgbImage};
use torogao_edit_broker::{
    EditConfig, ModelFile, TURBO_LORA_STEM, sd_cli_argv, sha256_file_hex, write_model_provenance,
};

/// The estate weight files, by their names of record in the
/// ComfyUI model tree.
const DIT_FILE: &str = "qwen-image-2.1-step90000-FP8-comfy.safetensors";
const CONDITIONER_FILE: &str = "qwen3vl_8b_int8_convrot.safetensors";
const VAE_FILE: &str = "qwen_image_2.1_vae_bf16.safetensors";

/// The seed edit-local.py uses when none is named; the broker
/// always passes one explicitly, this default only serves
/// hand runs of this driver.
const SEED_DEFAULT: u64 = 2701;

struct Job {
    canvas: PathBuf,
    prompt_file: PathBuf,
    prefix: String,
    config: EditConfig,
    seed: u64,
    mask_path: Option<PathBuf>,
    auto_mask: bool,
    feather: u32,
    threshold: u8,
    dilate: u32,
}

fn env_path(name: &str, default: PathBuf) -> PathBuf {
    std::env::var_os(name).map(PathBuf::from).unwrap_or(default)
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default())
}

fn fail(message: impl std::fmt::Display) -> ! {
    eprintln!("torogao-edit-sd-driver: {message}");
    std::process::exit(1);
}

fn parse_args(args: &[String]) -> Job {
    if args.is_empty() || args[0] != "edit" {
        fail(
            "usage: torogao-edit-sd-driver edit <canvas.png> <prompt.txt> \
              <prefix> [--turbo] [--seed N] [--mask <mask.png> | \
              --auto-mask] [--feather PX] [--mask-threshold T] \
              [--mask-dilate PX]",
        );
    }
    if args.len() < 4 {
        fail("edit needs <canvas.png> <prompt.txt> <prefix>");
    }
    let mut job = Job {
        canvas: PathBuf::from(&args[1]),
        prompt_file: PathBuf::from(&args[2]),
        prefix: args[3].clone(),
        config: EditConfig::Faithful,
        seed: SEED_DEFAULT,
        mask_path: None,
        auto_mask: false,
        feather: 8,
        threshold: 28,
        dilate: 6,
    };
    let mut i = 4;
    while i < args.len() {
        let value = |i: usize| -> String {
            args.get(i + 1)
                .cloned()
                .unwrap_or_else(|| fail(format!("{} needs a value", args[i])))
        };
        match args[i].as_str() {
            "--turbo" | "--fast" => job.config = EditConfig::Turbo,
            "--omni" => fail(
                "config \"omni\" is refused by name: its proof verdict \
                 (primo-local-edit-route RECORD.md, 2026-11-27) is that it \
                 re-composes the frame instead of editing it — identity, \
                 pose, and props re-rolled. The broker refuses it; so \
                 does this driver.",
            ),
            "--seed" => {
                job.seed = value(i)
                    .parse()
                    .unwrap_or_else(|_| fail("--seed must be a non-negative integer"));
                i += 1;
            }
            "--mask" => {
                job.mask_path = Some(PathBuf::from(value(i)));
                i += 1;
            }
            "--auto-mask" => job.auto_mask = true,
            "--feather" => {
                job.feather = value(i)
                    .parse()
                    .unwrap_or_else(|_| fail("--feather must be a non-negative integer"));
                i += 1;
            }
            "--mask-threshold" => {
                job.threshold = value(i)
                    .parse()
                    .unwrap_or_else(|_| fail("--mask-threshold must be 0-255"));
                i += 1;
            }
            "--mask-dilate" => {
                job.dilate = value(i)
                    .parse()
                    .unwrap_or_else(|_| fail("--mask-dilate must be a non-negative integer"));
                i += 1;
            }
            other => fail(format!("unknown argument {other:?}")),
        }
        i += 1;
    }
    if job.mask_path.is_some() && job.auto_mask {
        fail("--mask and --auto-mask are mutually exclusive");
    }
    job
}

/// The output size for an edit of a `w`×`h` canvas: each side
/// floored to a multiple of 32, the Qwen route's rounding of
/// record (a 1296×1616 canvas returns at 1280×1600).
fn edit_size(w: u32, h: u32) -> (u32, u32) {
    ((w / 32).max(1) * 32, (h / 32).max(1) * 32)
}

/// Hash the weight files this run loaded and write the
/// job's model provenance beside its artefacts
/// (`<prefix>_provenance.json`), so the broker's record can
/// pin the edit stack by hash (generation-record/1,
/// rewrite #8). The files are the ones `run_sd_cli` just
/// passed to sd-cli, resolved from the same model tree.
fn write_provenance(job: &Job, output_dir: &Path) {
    let model_dir = env_path("TOROGAO_EDIT_MODEL_DIR", home().join("ComfyUI/models"));
    let mut files = vec![
        (
            "diffusion_model",
            model_dir.join("diffusion_models").join(DIT_FILE),
        ),
        (
            "text_encoder",
            model_dir.join("text_encoders").join(CONDITIONER_FILE),
        ),
        ("vae", model_dir.join("vae").join(VAE_FILE)),
    ];
    if job.config == EditConfig::Turbo {
        files.push((
            "lora",
            model_dir
                .join("loras")
                .join(format!("{TURBO_LORA_STEM}.safetensors")),
        ));
    }
    let mut models = Vec::new();
    for (role, path) in files {
        let sha256 = sha256_file_hex(&path).unwrap_or_else(|e| {
            fail(format!(
                "cannot hash weight file {} for the provenance record: {e}",
                path.display()
            ))
        });
        models.push(ModelFile {
            role: role.to_string(),
            file: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            sha256: Some(sha256),
        });
    }
    if let Err(e) = write_model_provenance(output_dir, &job.prefix, &models) {
        fail(format!("cannot write the model provenance record: {e}"));
    }
}

fn run_sd_cli(job: &Job, prompt: &str, raw_out: &Path) -> Result<(), String> {
    let sd_cli = env_path(
        "TOROGAO_EDIT_SD_CLI",
        home().join(".local/share/pax/tg-parity-qwen-20261130/src/build-cuda/bin/sd-cli"),
    );
    let model_dir = env_path("TOROGAO_EDIT_MODEL_DIR", home().join("ComfyUI/models"));
    let canvas = image::open(&job.canvas)
        .map_err(|e| format!("cannot read canvas {}: {e}", job.canvas.display()))?;
    let (width, height) = edit_size(canvas.width(), canvas.height());
    let turbo = job.config == EditConfig::Turbo;
    let argv = sd_cli_argv(
        &model_dir.join("diffusion_models").join(DIT_FILE),
        &model_dir.join("text_encoders").join(CONDITIONER_FILE),
        &model_dir.join("vae").join(VAE_FILE),
        turbo.then(|| model_dir.join("loras")),
        &job.canvas,
        prompt,
        job.config,
        job.seed,
        width,
        height,
        raw_out,
    );
    let mut command = Command::new(&sd_cli);
    command.args(&argv);
    if let Ok(gpu) = std::env::var("TOROGAO_EDIT_SD_GPU") {
        if !gpu.is_empty() {
            command.env("CUDA_DEVICE_ORDER", "PCI_BUS_ID");
            command.env("CUDA_VISIBLE_DEVICES", gpu);
        }
    } else {
        // Primo's A6000 under PCI order; see the crate docs.
        command.env("CUDA_DEVICE_ORDER", "PCI_BUS_ID");
        command.env("CUDA_VISIBLE_DEVICES", "1");
    }
    println!(
        "[qwen-edit-sd {} seed={}] {} {}",
        job.config.name(),
        job.seed,
        sd_cli.display(),
        argv.iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    );
    let status = command
        .status()
        .map_err(|e| format!("cannot spawn sd-cli {}: {e}", sd_cli.display()))?;
    if !status.success() {
        return Err(format!("sd-cli exited {status}"));
    }
    if !raw_out.is_file() {
        return Err(format!(
            "sd-cli exited 0 but wrote no output at {}",
            raw_out.display()
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Compositing — the port of edit-local.py's driver-side logic.

/// Edit-region alpha at EDIT resolution, float in [0,1],
/// pre-feather. Mirrors `build_mask` in edit-local.py.
fn build_mask(
    canvas: &RgbImage,
    edit: &RgbImage,
    mask_path: Option<&Path>,
    threshold: u8,
    dilate: u32,
) -> Result<Vec<f32>, String> {
    let (w, h) = (edit.width(), edit.height());
    if let Some(path) = mask_path {
        let m = image::open(path)
            .map_err(|e| format!("cannot read mask {}: {e}", path.display()))?
            .to_luma8();
        let m = image::imageops::resize(&m, w, h, image::imageops::FilterType::Triangle);
        return Ok(m.pixels().map(|p| f32::from(p[0]) / 255.0).collect());
    }
    let canvas_e = image::imageops::resize(canvas, w, h, image::imageops::FilterType::Lanczos3);
    let mut binary = GrayImage::new(w, h);
    for (bp, (cp, ep)) in binary
        .pixels_mut()
        .zip(canvas_e.pixels().zip(edit.pixels()))
    {
        let diff = (0..3)
            .map(|c| (i16::from(cp[c]) - i16::from(ep[c])).unsigned_abs())
            .max()
            .unwrap_or(0);
        bp[0] = if diff > u16::from(threshold) { 255 } else { 0 };
    }
    let binary = extremum_filter(&binary, 3, false); // MinFilter(3): kill specks
    let binary = if dilate > 0 {
        extremum_filter(&binary, 2 * dilate + 1, true) // MaxFilter(2d+1)
    } else {
        binary
    };
    Ok(binary.pixels().map(|p| f32::from(p[0]) / 255.0).collect())
}

/// A square extremum (min or max) filter of odd `size`,
/// computed as two separable passes — the same result as the
/// 2-D window, at a fraction of the cost. Edge handling
/// clamps to the border pixel, as PIL's filters do.
fn extremum_filter(img: &GrayImage, size: u32, take_max: bool) -> GrayImage {
    if size <= 1 {
        return img.clone();
    }
    let (w, h) = (img.width() as i64, img.height() as i64);
    let r = i64::from(size / 2);
    let pick = |a: u8, b: u8| if take_max { a.max(b) } else { a.min(b) };
    let pass = |src: &GrayImage, horizontal: bool| -> GrayImage {
        let mut out = GrayImage::new(src.width(), src.height());
        for y in 0..h {
            for x in 0..w {
                let mut acc = if take_max { 0 } else { 255 };
                for k in -r..=r {
                    let (sx, sy) = if horizontal {
                        ((x + k).clamp(0, w - 1), y)
                    } else {
                        (x, (y + k).clamp(0, h - 1))
                    };
                    acc = pick(acc, src.get_pixel(sx as u32, sy as u32)[0]);
                }
                out.put_pixel(x as u32, y as u32, Luma([acc]));
            }
        }
        out
    };
    pass(&pass(img, true), false)
}

/// A gaussian blur over an alpha plane held as a GrayImage,
/// via the `image` crate. See the crate docs for the named
/// kernel difference from PIL's GaussianBlur.
fn blur_alpha(alpha: &[f32], w: u32, h: u32, sigma: f32) -> Vec<f32> {
    let img: GrayImage = ImageBuffer::from_fn(w, h, |x, y| {
        Luma([(alpha[(y * w + x) as usize] * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8])
    });
    let blurred = image::imageops::blur(&img, sigma);
    blurred.pixels().map(|p| f32::from(p[0]) / 255.0).collect()
}

struct CompositeStats {
    coverage_pct: f64,
    full_pct: f64,
    outside_max_diff: u16,
}

/// Composite `edit_path` onto the canvas inside the edit
/// region and write the composited frame and the final alpha.
/// Mirrors `composite` in edit-local.py, including its
/// self-check: the outside-region max abs diff must be 0.
fn composite(
    job: &Job,
    edit_path: &Path,
    out_path: &Path,
    mask_out_path: &Path,
) -> Result<CompositeStats, String> {
    let canvas = image::open(&job.canvas)
        .map_err(|e| format!("cannot read canvas: {e}"))?
        .to_rgb8();
    let mut edit = image::open(edit_path)
        .map_err(|e| format!("cannot read edit: {e}"))?
        .to_rgb8();
    let (ew, eh) = (edit.width(), edit.height());
    let mut alpha = build_mask(
        &canvas,
        &edit,
        job.mask_path.as_deref(),
        job.threshold,
        job.dilate,
    )?;
    if job.feather > 0 {
        alpha = blur_alpha(&alpha, ew, eh, job.feather as f32);
    }
    // Core gain: a plain gaussian feather never lets the
    // region's core reach full alpha, which would deliver a
    // blend instead of the edit. Gain 2 + clip saturates the
    // core and keeps the ramp at the boundary.
    for a in &mut alpha {
        *a = (*a * 2.0).clamp(0.0, 1.0);
    }
    let (cw, ch) = (canvas.width(), canvas.height());
    if edit.dimensions() != canvas.dimensions() {
        let alpha_img: GrayImage = ImageBuffer::from_fn(ew, eh, |x, y| {
            Luma([(alpha[(y * ew + x) as usize] * 255.0)
                .round()
                .clamp(0.0, 255.0) as u8])
        });
        let alpha_img =
            image::imageops::resize(&alpha_img, cw, ch, image::imageops::FilterType::Triangle);
        alpha = alpha_img
            .pixels()
            .map(|p| f32::from(p[0]) / 255.0)
            .collect();
        edit = image::imageops::resize(&edit, cw, ch, image::imageops::FilterType::Lanczos3);
    }
    for a in &mut alpha {
        if *a < 1.0 / 255.0 {
            *a = 0.0;
        }
    }
    let mut out = RgbImage::new(cw, ch);
    let mut outside_max_diff: u16 = 0;
    let mut covered: u64 = 0;
    let mut full: u64 = 0;
    for (i, (op, (cp, ep))) in out
        .pixels_mut()
        .zip(canvas.pixels().zip(edit.pixels()))
        .enumerate()
    {
        let a = alpha[i];
        if a > 0.0 {
            covered += 1;
        }
        if a >= 1.0 {
            full += 1;
        }
        for c in 0..3 {
            op[c] = (a * f32::from(ep[c]) + (1.0 - a) * f32::from(cp[c]))
                .round()
                .clamp(0.0, 255.0) as u8;
        }
        if a == 0.0 {
            let diff = (0..3)
                .map(|c| (i16::from(op[c]) - i16::from(cp[c])).unsigned_abs())
                .max()
                .unwrap_or(0);
            outside_max_diff = outside_max_diff.max(diff);
        }
    }
    let total = f64::from(cw) * f64::from(ch);
    let stats = CompositeStats {
        coverage_pct: 100.0 * covered as f64 / total,
        full_pct: 100.0 * full as f64 / total,
        outside_max_diff,
    };
    if outside_max_diff != 0 {
        return Err(format!(
            "composite self-check FAILED: outside-region max diff {outside_max_diff} != 0"
        ));
    }
    DynamicImage::ImageRgb8(out)
        .save(out_path)
        .map_err(|e| format!("cannot write {}: {e}", out_path.display()))?;
    let alpha_img: GrayImage = ImageBuffer::from_fn(cw, ch, |x, y| {
        Luma([(alpha[(y * cw + x) as usize] * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8])
    });
    DynamicImage::ImageLuma8(alpha_img)
        .save(mask_out_path)
        .map_err(|e| format!("cannot write {}: {e}", mask_out_path.display()))?;
    Ok(stats)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["--stop"] {
        // The sd seat is a per-run subprocess; there is no
        // server to stop and no GPU memory held between jobs.
        println!("server stop signalled (sd seat: no standing server)");
        return;
    }
    let job = parse_args(&args);
    let prompt = std::fs::read_to_string(&job.prompt_file).unwrap_or_else(|e| {
        fail(format!(
            "cannot read prompt {}: {e}",
            job.prompt_file.display()
        ))
    });
    let prompt = prompt.trim().to_string();
    let output_dir = env_path(
        "TOROGAO_EDIT_SD_OUTPUT_DIR",
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|p| p.join("output")))
            .unwrap_or_else(|| PathBuf::from("output")),
    );
    if let Err(e) = std::fs::create_dir_all(&output_dir) {
        fail(format!(
            "cannot create output dir {}: {e}",
            output_dir.display()
        ));
    }
    let raw_out = output_dir.join(format!("{}_00001_.png", job.prefix));
    if let Err(message) = run_sd_cli(&job, &prompt, &raw_out) {
        fail(message);
    }
    println!(
        "[qwen-edit-sd {} seed={}] done: [{}]",
        job.config.name(),
        job.seed,
        raw_out.display()
    );
    write_provenance(&job, &output_dir);
    if job.mask_path.is_some() || job.auto_mask {
        let comp_out = output_dir.join(format!("{}_comp.png", job.prefix));
        let mask_out = output_dir.join(format!("{}_mask.png", job.prefix));
        match composite(&job, &raw_out, &comp_out, &mask_out) {
            Ok(stats) => println!(
                "[composite] {} coverage={:.2}% full={:.2}% outside_max_diff={}",
                comp_out.display(),
                stats.coverage_pct,
                stats.full_pct,
                stats.outside_max_diff
            ),
            Err(message) => fail(message),
        }
    }
}
