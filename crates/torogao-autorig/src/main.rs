//! `torogao-autorig` CLI — the hand-usable surface over the
//! library (dual usability: same code path, neither a stub).
//!
//! ```text
//! torogao-autorig rig <in.glb|in.obj> <out.glb>
//! torogao-autorig census <rigged.glb>
//! ```

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(|s| s.as_str()) {
        Some("rig") if args.len() == 4 => {
            let input = std::path::Path::new(&args[2]);
            match torogao_autorig::rig_file(input) {
                Ok((rigged, bytes)) => {
                    if let Err(e) = std::fs::write(&args[3], &bytes) {
                        eprintln!("torogao-autorig: write {}: {e}", args[3]);
                        return ExitCode::FAILURE;
                    }
                    let c = torogao_autorig::census::census_in_memory(
                        &rigged.skin,
                        rigged.mesh.positions.len(),
                    );
                    println!(
                        "rigged {} vertices, {} bones, clips: {}",
                        c.vertices,
                        c.joint_names.len(),
                        rigged
                            .clips
                            .iter()
                            .map(|c| c.name)
                            .collect::<Vec<_>>()
                            .join(", ")
                    );
                    for clip in &rigged.clips {
                        let min_y = torogao_autorig::clips::clip_min_foot_y(
                            clip,
                            &rigged.skeleton,
                            &rigged.skin,
                            &rigged.mesh.positions,
                        );
                        println!("clip {:<5} min foot y {:+.6} m", clip.name, min_y);
                    }
                    println!("wrote {}", args[3]);
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("torogao-autorig: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("census") if args.len() == 3 => {
            let bytes = match std::fs::read(&args[2]) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("torogao-autorig: read {}: {e}", args[2]);
                    return ExitCode::FAILURE;
                }
            };
            match torogao_autorig::census::census_glb_bytes(&bytes) {
                Ok(c) => {
                    print!("{c}");
                    match c.assert_gate() {
                        Ok(()) => {
                            println!("census gate: PASS");
                            ExitCode::SUCCESS
                        }
                        Err(why) => {
                            println!("census gate: FAIL — {why}");
                            ExitCode::FAILURE
                        }
                    }
                }
                Err(e) => {
                    eprintln!("torogao-autorig: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        _ => {
            eprintln!(
                "usage:\n  torogao-autorig rig <in.glb|in.obj> <out.glb>\n  torogao-autorig census <rigged.glb>"
            );
            ExitCode::FAILURE
        }
    }
}
