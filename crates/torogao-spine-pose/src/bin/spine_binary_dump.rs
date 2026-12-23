//! spine-binary-dump — the hand surface of the Spine 4.2 binary
//! reader (dual-usability doctrine): parse a `.skel` file into the
//! estate model and print a deterministic census of what was read.
//!
//!   spine-binary-dump <file.skel>... [--full]
//!
//! The default summary prints counts per section and per
//! animation, plus the reader's carriage ledger. `--full` prints
//! every key of every timeline; the full dump of a file is
//! byte-identical across runs (the twin-run determinism check) and
//! is the artefact the corpus counts are reconciled against.
//! Exit code is non-zero if any file fails to parse or is not
//! consumed exactly.

use std::process::ExitCode;

use torogao_spine_pose::model::*;
use torogao_spine_pose::{read_binary_counted, BinaryCarriage};

fn attachment_desc(a: &Attachment) -> String {
    match a {
        Attachment::Region {
            path,
            width,
            height,
            ..
        } => {
            format!("region path={:?} {}x{}", path, width, height)
        }
        Attachment::Mesh {
            path,
            vertices,
            triangles,
            hull,
            ..
        } => format!(
            "mesh path={:?} verts={} tris={} hull={}",
            path,
            vertices.count(),
            triangles.len() / 3,
            hull
        ),
        Attachment::LinkedMesh {
            path, parent, skin, ..
        } => {
            format!("linked path={:?} parent={:?} skin={:?}", path, parent, skin)
        }
        Attachment::BoundingBox { vertex_count, .. } => format!("bbox verts={}", vertex_count),
        Attachment::Path {
            vertex_count,
            closed,
            ..
        } => {
            format!("path verts={} closed={}", vertex_count, closed)
        }
        Attachment::Point { x, y, .. } => format!("point {},{}", x, y),
        Attachment::Clipping {
            end_slot,
            vertex_count,
            ..
        } => {
            format!("clipping end={} verts={}", end_slot, vertex_count)
        }
    }
}

fn dump_full(skel: &SkeletonData) {
    for (i, b) in skel.bones.iter().enumerate() {
        println!(
            "bone {} {:?} parent={:?} len={:?} xy=({:?},{:?}) rot={:?} scale=({:?},{:?}) shear=({:?},{:?}) mode={} skin_req={}",
            i, b.name, b.parent, b.length, b.x, b.y, b.rotation, b.scale_x, b.scale_y, b.shear_x, b.shear_y,
            b.transform_mode, b.skin_required
        );
    }
    for (i, s) in skel.slots.iter().enumerate() {
        println!(
            "slot {} {:?} bone={} color={:?} dark={:?} att={:?} blend={}",
            i, s.name, s.bone, s.color, s.dark, s.attachment, s.blend
        );
    }
    for (i, c) in skel.ik.iter().enumerate() {
        println!(
            "ik {} {:?} order={} bones={:?} target={} mix={:?} soft={:?} bend+={} comp={} stretch={} uniform={}",
            i, c.name, c.order, c.bones, c.target, c.mix, c.softness, c.bend_positive, c.compress, c.stretch, c.uniform
        );
    }
    for (i, c) in skel.transform.iter().enumerate() {
        println!(
            "transform {} {:?} order={} bone={} target={} local={} rel={} mixes=({:?},{:?},{:?},{:?},{:?},{:?})",
            i, c.name, c.order, c.bone, c.target, c.local, c.relative, c.rotate_mix, c.translate_mix,
            c.translate_mix_y, c.scale_mix, c.scale_mix_y, c.shear_mix
        );
    }
    for (i, c) in skel.path.iter().enumerate() {
        println!(
            "path {} {:?} order={} bones={:?} slot={} modes=({},{},{}) pos={:?} spacing={:?} mixes=({:?},{:?})",
            i, c.name, c.order, c.bones, c.target_slot, c.position_mode, c.spacing_mode, c.rotate_mode,
            c.position, c.spacing, c.rotate_mix, c.translate_mix
        );
    }
    for (i, c) in skel.physics.iter().enumerate() {
        println!(
            "physics {} {:?} order={} bone={} x={:?} y={:?} rot={:?} limit={:?} inertia={:?} strength={:?} damping={:?} mass={:?} gravity={:?} fps={:?}",
            i, c.name, c.order, c.bone, c.x, c.y, c.rotate, c.limit, c.inertia, c.strength, c.damping, c.mass,
            c.gravity, c.fps
        );
    }
    for (i, skin) in skel.skins.iter().enumerate() {
        println!(
            "skin {} {:?} bones={:?} ik={:?} transform={:?} path={:?} physics={:?}",
            i, skin.name, skin.bones, skin.ik, skin.transform, skin.path, skin.physics
        );
        for (slot, placeholder, name, att) in &skin.attachments {
            println!(
                "  att slot={} placeholder={:?} name={:?} {}",
                slot,
                placeholder,
                name,
                attachment_desc(att)
            );
        }
    }
    for (i, e) in skel.events.iter().enumerate() {
        println!(
            "event {} {:?} int={} float={:?} string={:?} audio={:?} vol={:?} bal={:?}",
            i, e.name, e.int, e.float, e.string, e.audio, e.volume, e.balance
        );
    }
    for anim in &skel.animations {
        println!("anim {:?} duration={:?}", anim.name, anim.duration());
        for (bone, tls) in &anim.bones {
            for tl in tls {
                println!("  bone-tl bone={} {:?}", bone, tl);
            }
        }
        for (slot, tls) in &anim.slots {
            for tl in tls {
                println!("  slot-tl slot={} {:?}", slot, tl);
            }
        }
        for (idx, keys) in &anim.ik {
            println!("  ik-tl idx={} {:?}", idx, keys);
        }
        for (idx, keys) in &anim.transform {
            println!("  transform-tl idx={} {:?}", idx, keys);
        }
        for (idx, kind, keys) in &anim.path {
            println!("  path-tl idx={} kind={} {:?}", idx, kind, keys);
        }
        for (idx, props) in &anim.physics {
            println!("  physics-tl idx={} {:?}", idx, props);
        }
        for (skin, slot, name, keys) in &anim.deform {
            println!(
                "  deform-tl skin={} slot={} att={:?} {:?}",
                skin, slot, name, keys
            );
        }
        for (skin, slot, name, keys) in &anim.sequences {
            println!(
                "  sequence-tl skin={} slot={} att={:?} {:?}",
                skin, slot, name, keys
            );
        }
        for (time, changes) in &anim.draw_order {
            println!("  draw-order t={:?} {:?}", time, changes);
        }
        for (time, idx, int, float, string) in &anim.events {
            println!(
                "  event-tl t={:?} idx={} int={} float={:?} string={:?}",
                time, idx, int, float, string
            );
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let full = args.iter().any(|a| a == "--full");
    let files: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    if files.is_empty() {
        eprintln!("usage: spine-binary-dump <file.skel>... [--full]");
        return ExitCode::from(2);
    }
    let mut rc = ExitCode::SUCCESS;
    for path in files {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("{path}: read failed: {e}");
                rc = ExitCode::from(1);
                continue;
            }
        };
        let mut carriage = BinaryCarriage::default();
        match read_binary_counted(&bytes, &mut carriage) {
            Ok(skel) => {
                let attachments: usize = skel.skins.iter().map(|s| s.attachments.len()).sum();
                let timelines: usize = skel
                    .animations
                    .iter()
                    .map(|a| {
                        a.bones.values().map(|v| v.len()).sum::<usize>()
                            + a.slots.values().map(|v| v.len()).sum::<usize>()
                            + a.ik.len()
                            + a.transform.len()
                            + a.path.len()
                            + a.physics.len()
                            + a.deform.len()
                            + a.sequences.len()
                            + a.draw_order.len()
                            + a.events.len()
                    })
                    .sum();
                println!(
                    "{}: version={} hash={} bones={} slots={} skins={} attachments={} ik={} transform={} path={} physics={} events={} animations={} timelines={}",
                    path,
                    skel.version,
                    skel.hash,
                    skel.bones.len(),
                    skel.slots.len(),
                    skel.skins.len(),
                    attachments,
                    skel.ik.len(),
                    skel.transform.len(),
                    skel.path.len(),
                    skel.physics.len(),
                    skel.events.len(),
                    skel.animations.len(),
                    timelines
                );
                for anim in &skel.animations {
                    println!(
                        "  anim {:?} duration={:?} bone_tls={} slot_tls={} ik={} transform={} path={} deform={} sequences={} draw_order={} events={}",
                        anim.name,
                        anim.duration(),
                        anim.bones.values().map(|v| v.len()).sum::<usize>(),
                        anim.slots.values().map(|v| v.len()).sum::<usize>(),
                        anim.ik.len(),
                        anim.transform.len(),
                        anim.path.len(),
                        anim.deform.len(),
                        anim.sequences.len(),
                        anim.draw_order.len(),
                        anim.events.len()
                    );
                }
                println!("  carriage: {:?}", carriage);
                if full {
                    dump_full(&skel);
                }
            }
            Err(e) => {
                eprintln!("{path}: {e}");
                rc = ExitCode::from(1);
            }
        }
    }
    rc
}
