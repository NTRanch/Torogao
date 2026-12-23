//! spine-proof — the R2 rendered proof.
//!
//! Drives one parsed animation (default: Delilah_Main "Idle")
//! through the estate compositor and software rasterizer and
//! writes PNG frames to `--out`. Headless CPU rasterisation:
//! no window, no display server, nothing left running. Fails
//! loudly (exit 3) if the pose does not actually move between
//! the first frame and the loop midpoint — a static render is
//! not a proof.
//!
//! Usage: spine-proof [--skeleton NAME] [--anim NAME]
//!        [--skin NAME] [--fps N] [--height PX] --out DIR

use std::path::PathBuf;
use std::process::ExitCode;

use torogao_spine_compositor::bind::bind_skeleton;
use torogao_spine_compositor::compositor::Compositor;
use torogao_spine_compositor::png;
use torogao_succubus::spine_stage;

fn arg(args: &[String], flag: &str, default: &str) -> String {
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| w[1].clone())
        .unwrap_or_else(|| default.to_string())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let skeleton_name = arg(&args, "--skeleton", "Delilah_Main");
    let anim_name = arg(&args, "--anim", "Idle");
    let skin = arg(&args, "--skin", "default");
    let fps: f32 = arg(&args, "--fps", "12").parse().unwrap_or(12.0);
    let height: usize = arg(&args, "--height", "512").parse().unwrap_or(512);
    let out = match args.windows(2).find(|w| w[0] == "--out") {
        Some(w) => PathBuf::from(&w[1]),
        None => {
            eprintln!("spine-proof: --out DIR is required");
            return ExitCode::from(2);
        }
    };

    let skel = match spine_stage::load(&skeleton_name) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("spine-proof: parse {skeleton_name}: {e}");
            return ExitCode::from(2);
        }
    };
    let anim = match skel.animations.iter().find(|a| a.name == anim_name) {
        Some(a) => a.clone(),
        None => {
            let names: Vec<&str> = skel.animations.iter().map(|a| a.name.as_str()).collect();
            eprintln!("spine-proof: no animation {anim_name:?}; has {names:?}");
            return ExitCode::from(2);
        }
    };
    let duration = anim.duration();
    if duration <= 0.0 {
        eprintln!("spine-proof: animation {anim_name:?} has zero duration");
        return ExitCode::from(2);
    }
    let comp = Compositor::new(bind_skeleton(skel));

    if let Err(e) = std::fs::create_dir_all(&out) {
        eprintln!("spine-proof: mkdir {}: {e}", out.display());
        return ExitCode::from(2);
    }
    let frames = (duration * fps).ceil() as usize;
    // Pass 1: evaluate every frame and take the union of the
    // posed geometry as the render bounds (the header AABB is
    // the editor's setup-pose box, not the animated extent).
    let mut evaluated = Vec::with_capacity(frames);
    let (mut minx, mut miny) = (f32::INFINITY, f32::INFINITY);
    let (mut maxx, mut maxy) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for i in 0..frames {
        let t = i as f32 / fps;
        let frame = comp.frame(&anim, &skin, t);
        for it in &frame.items {
            for v in &it.vertices {
                minx = minx.min(v[0]);
                miny = miny.min(v[1]);
                maxx = maxx.max(v[0]);
                maxy = maxy.max(v[1]);
            }
        }
        evaluated.push(frame);
    }
    if !minx.is_finite() {
        eprintln!("spine-proof: no geometry in any frame — not a proof");
        return ExitCode::from(3);
    }
    let pad = 0.05 * (maxx - minx).max(maxy - miny);
    let bounds = (
        minx - pad,
        miny - pad,
        (maxx - minx) + 2.0 * pad,
        (maxy - miny) + 2.0 * pad,
    );
    let width = ((height as f32 * bounds.2 / bounds.3).round() as usize).max(1);
    let mut first_verts: Vec<[f32; 2]> = Vec::new();
    let mut mid_verts: Vec<[f32; 2]> = Vec::new();
    let mut items_min = usize::MAX;
    let mut items_max = 0usize;
    for (i, frame) in evaluated.iter().enumerate() {
        items_min = items_min.min(frame.items.len());
        items_max = items_max.max(frame.items.len());
        let flat: Vec<[f32; 2]> = frame
            .items
            .iter()
            .flat_map(|it| it.vertices.iter().copied())
            .collect();
        if i == 0 {
            first_verts = flat.clone();
        }
        if i == frames / 2 {
            mid_verts = flat;
        }
        let rgba = png::rasterize(frame, bounds, width, height);
        let path = out.join(format!("frame-{i:03}.png"));
        if let Err(e) = std::fs::write(&path, png::encode_png(&rgba, width, height)) {
            eprintln!("spine-proof: write {}: {e}", path.display());
            return ExitCode::from(2);
        }
    }
    // Motion check: the midpoint pose must differ from frame 0.
    let motion: f32 = first_verts
        .iter()
        .zip(mid_verts.iter())
        .map(|(a, b)| (a[0] - b[0]).abs() + (a[1] - b[1]).abs())
        .sum();
    println!(
        "spine-proof: skeleton={skeleton_name} anim={anim_name:?} skin={skin} duration={duration:.4}s frames={frames} size={width}x{height} items={items_min}..={items_max} motion_l1={motion:.2}"
    );
    if motion <= 0.0 || first_verts.len() != mid_verts.len() {
        eprintln!("spine-proof: pose did not move — not a proof");
        return ExitCode::from(3);
    }
    ExitCode::SUCCESS
}
