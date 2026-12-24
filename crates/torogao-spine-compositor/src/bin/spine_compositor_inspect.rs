//! spine-compositor-inspect — the hand surface of the compositor
//! (dual-usability doctrine: every mechanism in this crate is
//! usable through code and by hand).
//!
//! Live route:
//!   spine-compositor-inspect <skeleton.json> --anim <name>
//!       --t <seconds> [--skin <name>] [--png <out.png>] [--json]
//!
//! Baked route:
//!   spine-compositor-inspect --rig <rig.json> --clip <clip.json>
//!       --sidecar <sidecar.json> --frame <n> [--skin <name>]
//!       [--png <out.png>] [--json]
//!
//! The PNG preview is a software rasterization of the emitted
//! FrameGeometry (light colours, clipping honoured) — an
//! inspection surface, not a renderer.

use std::process::ExitCode;

use torogao_spine_compositor::{bind_rig, bind_skeleton, png, Compositor};
use torogao_spine_pose::read_json::read_json;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let json_out = args.iter().any(|a| a == "--json");
    let skin = arg(&args, "--skin").unwrap_or_else(|| "default".to_string());
    let (frame, skel_bounds) = if let Some(rig_path) = arg(&args, "--rig") {
        let (Some(clip_path), Some(sidecar_path), Some(frame_s)) = (
            arg(&args, "--clip"),
            arg(&args, "--sidecar"),
            arg(&args, "--frame"),
        ) else {
            eprintln!("baked route needs --clip, --sidecar and --frame");
            return ExitCode::from(2);
        };
        let rig: serde_json::Value = match std::fs::read_to_string(&rig_path)
            .map_err(|e| e.to_string())
            .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
        {
            Ok(v) => v,
            Err(e) => {
                eprintln!("rig read: {e}");
                return ExitCode::from(2);
            }
        };
        let clip_v: serde_json::Value = match std::fs::read_to_string(&clip_path)
            .map_err(|e| e.to_string())
            .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
        {
            Ok(v) => v,
            Err(e) => {
                eprintln!("clip read: {e}");
                return ExitCode::from(2);
            }
        };
        let sidecar_v: serde_json::Value = match std::fs::read_to_string(&sidecar_path)
            .map_err(|e| e.to_string())
            .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
        {
            Ok(v) => v,
            Err(e) => {
                eprintln!("sidecar read: {e}");
                return ExitCode::from(2);
            }
        };
        let bound = match bind_rig(&rig, &clip_v, &sidecar_v) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("bind: {e}");
                return ExitCode::from(2);
            }
        };
        let frame_idx: u32 = frame_s.parse().unwrap_or(0);
        let comp = Compositor::new(bound.bound.clone());
        let bounds = {
            let s = &bound.bound.skel;
            (s.x, s.y, s.width, s.height)
        };
        (comp.frame_clip(&bound, &skin, frame_idx), bounds)
    } else {
        let Some(path) = args.first().filter(|a| !a.starts_with("--")) else {
            eprintln!(
                "usage: spine-compositor-inspect <skeleton.json> --anim <name> --t <seconds>"
            );
            return ExitCode::from(2);
        };
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("read: {e}");
                return ExitCode::from(2);
            }
        };
        let skel = match read_json(&text) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("parse: {e}");
                return ExitCode::from(2);
            }
        };
        let anim_name = arg(&args, "--anim").unwrap_or_default();
        let Some(anim) = skel
            .animations
            .iter()
            .find(|a| a.name == anim_name)
            .cloned()
        else {
            eprintln!(
                "animation '{anim_name}' not found; have: {}",
                skel.animations
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            return ExitCode::from(2);
        };
        let t: f32 = arg(&args, "--t")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.0);
        let bounds = (skel.x, skel.y, skel.width, skel.height);
        let comp = Compositor::new(bind_skeleton(skel));
        (comp.frame(&anim, &skin, t), bounds)
    };

    if let Some(png_path) = arg(&args, "--png") {
        let rgba = png::rasterize(&frame, skel_bounds, 480, 480);
        let bytes = png::encode_png(&rgba, 480, 480);
        if let Err(e) = std::fs::write(&png_path, bytes) {
            eprintln!("png write: {e}");
            return ExitCode::from(2);
        }
        println!("preview written: {png_path}");
    }
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&frame).unwrap_or_else(|_| "{}".to_string())
        );
    } else {
        println!(
            "{} draw items, {} clips, {} events",
            frame.items.len(),
            frame.clips.len(),
            frame.events.len()
        );
        for it in &frame.items {
            println!(
                "  {:<10} {:<10} verts={} light={:?} dark={:?} clip={}",
                it.slot,
                it.attachment,
                it.vertices.len(),
                it.light,
                it.dark,
                it.clip.as_deref().unwrap_or("-")
            );
        }
        for e in &frame.events {
            println!(
                "  event {} int={} float={} string={:?}",
                e.name, e.int, e.float, e.string
            );
        }
    }
    ExitCode::SUCCESS
}
