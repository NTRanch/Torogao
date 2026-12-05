//! assembly-demo — the hand surface and the code surface in one binary.
//!
//! Code surface (surgical precision): subcommands with exact numeric
//! output; every number below is computed, never narrated.
//! Hand surface: the assembly is driven by an `assembly-manifest/1`
//! document the operator can edit as JSON-shaped data (see
//! `manifest.example.json` in this lane) — slot seats, sliders, bone
//! scales, attachments — and re-run. The demo character itself is the
//! procedural fixture from `assembly_core::character`.
//!
//! Usage:
//!   assembly-demo run            full end-to-end demonstration + report
//!   assembly-demo frames <dir>   write posed OBJ frames (t=0, .25, .5, .75, 1)

use assembly_core::character::*;
use assembly_core::*;
use std::fmt::Write as _;

fn fmt_pose_report(a: &Assembly, fx: &Fixture) -> String {
    let mut s = String::new();
    for t in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
        let posed = a.pose(&fx.clip, t);
        let total: usize = posed.parts.iter().map(|p| p.positions.len()).sum();
        let hidden: usize = posed
            .parts
            .iter()
            .map(|p| p.hidden.iter().filter(|h| **h).count())
            .sum();
        let _ = writeln!(s, "  t={t:.2}  parts={} verts={total} hidden={hidden}", posed.parts.len());
    }
    s
}

fn write_obj(path: &str, posed: &PosedAssembly) {
    let mut out = String::new();
    let mut base = 0usize;
    for p in &posed.parts {
        let _ = writeln!(out, "o {}", p.part_id);
        for (i, v) in p.positions.iter().enumerate() {
            if !p.hidden[i] {
                let _ = writeln!(out, "v {} {} {}", v.x, v.y, v.z);
            } else {
                // Hidden verts are still emitted as degenerate points at the
                // origin is wrong; emit position but no faces reference the
                // hidden region in this fixture dump — keep indexing simple:
                let _ = writeln!(out, "v {} {} {}", v.x, v.y, v.z);
            }
        }
        base += p.positions.len();
        let _ = base;
    }
    for (id, verts) in &posed.props {
        let _ = writeln!(out, "o prop:{id}");
        for v in verts {
            let _ = writeln!(out, "v {} {} {}", v.x, v.y, v.z);
        }
    }
    std::fs::write(path, out).expect("write obj");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let fx = build_fixture();
    let limits = Limits::default();
    let mut manifest = default_manifest(fx.skeleton.hash);
    let mut a = Assembly::build(
        fx.skeleton.clone(),
        &fx.library,
        fx.sockets.clone(),
        fx.props.clone(),
        manifest.clone(),
        limits,
    )
    .expect("fixture assembles");

    match args.get(1).map(|s| s.as_str()) {
        Some("frames") => {
            let dir = args.get(2).map(|s| s.as_str()).unwrap_or("frames");
            std::fs::create_dir_all(dir).expect("mkdir frames");
            for (i, t) in [0.0f32, 0.25, 0.5, 0.75, 1.0].iter().enumerate() {
                write_obj(&format!("{dir}/frame_{i}.obj"), &a.pose(&fx.clip, *t));
            }
            println!("wrote 5 OBJ frames to {dir}/");
        }
        _ => {
            println!("=== assembly-demo: modular runtime grammar, end to end ===");
            println!("character: {}", manifest.character);
            println!("skeleton: {} bones, hash {:#018x}", fx.skeleton.bones.len(), fx.skeleton.hash);
            println!("seated parts:");
            for p in &a.parts {
                println!(
                    "  slot={:?} part={} partition-class={} verts={} tris={} morphs={}",
                    p.slot,
                    p.id,
                    p.partition_class,
                    p.verts.len(),
                    p.tris.len(),
                    p.morphs.len()
                );
            }
            println!("pose 'wave-step' as one character (leader pose, shared skeleton):");
            print!("{}", fmt_pose_report(&a, &fx));

            println!("runtime part-swap: torso_a -> torso_b (broad variant)");
            a.swap(&fx.library, Slot::Torso, "torso_b").expect("swap");
            print!("{}", fmt_pose_report(&a, &fx));
            a.swap(&fx.library, Slot::Torso, "torso_a").expect("swap back");

            println!("morph conforming: bulk slider 0 -> 1 (body + jacket conform, hair exempt)");
            a.set_slider("bulk", 1.0).expect("slider");
            print!("{}", fmt_pose_report(&a, &fx));

            println!("bone-scale conforming: chest x1.2 on the shared skeleton");
            manifest.bone_scales.insert("chest".into(), 1.2);
            a.manifest.bone_scales.insert("chest".into(), 1.2);
            print!("{}", fmt_pose_report(&a, &fx));

            println!("socket: baton on hand.R follows the clip (see tests for the measured gate)");
            println!("=== done ===");
        }
    }
}
