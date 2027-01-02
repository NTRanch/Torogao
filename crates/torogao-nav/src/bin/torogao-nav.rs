//! `torogao-nav`: the navmesh command-line face of the
//! torogao-nav crate, in the meshfit bin idiom.
//!
//! Subcommands:
//! - `build <obj> [--config <json>]`: build with the
//!   default (or given) config; print the text dump, the
//!   serialised byte count, and the FNV-1a hash of the
//!   serialisation.
//! - `dump <obj>`: same output as `build`.
//! - `path <obj> sx sy sz ex ey ez`: print the straight
//!   path points and total cost.
//! - `raycast <obj> sx sy sz ex ey ez`: print hit flag,
//!   hit fraction, point, and normal.
//! - `probe <obj>`: print the stage-by-stage probe
//!   report (build statistics and the region map).

use std::process::ExitCode;
use torogao_nav::{Config, NavMesh, obj};

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn point_arg(args: &[String], offset: usize) -> Result<[f32; 3], String> {
    let mut point = [0.0f32; 3];
    for (i, axis) in point.iter_mut().enumerate() {
        let token = args
            .get(offset + i)
            .ok_or_else(|| "missing coordinate argument".to_string())?;
        *axis = token
            .parse::<f32>()
            .map_err(|_| format!("unparseable coordinate '{token}'"))?;
    }
    Ok(point)
}

fn load_config(args: &[String]) -> Result<Config, String> {
    for (i, arg) in args.iter().enumerate() {
        if arg == "--config" {
            let text = args
                .get(i + 1)
                .ok_or_else(|| "--config needs a JSON value".to_string())?;
            return serde_json::from_str::<Config>(text)
                .map_err(|err| format!("invalid --config JSON: {err}"));
        }
    }
    Ok(Config::default())
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first() else {
        return Err(
            "usage: torogao-nav <build|dump|path|raycast|probe> <obj> [args] [--config <json>]"
                .to_string(),
        );
    };
    let Some(obj_path) = args.get(1) else {
        return Err("missing <obj> path".to_string());
    };
    let config = load_config(&args)?;
    let mesh = obj::parse_file(std::path::Path::new(obj_path)).map_err(|err| err.to_string())?;
    match command.as_str() {
        "build" | "dump" => {
            let nav = NavMesh::build(&mesh, &config).map_err(|err| err.to_string())?;
            let bytes = nav.to_bytes();
            print!("{}", nav.dump());
            println!("bytes {}", bytes.len());
            println!("fnv1a {:016x}", fnv1a(&bytes));
            Ok(())
        }
        "probe" => {
            let nav = NavMesh::build(&mesh, &config).map_err(|err| err.to_string())?;
            print!("{}", nav.probe_report());
            Ok(())
        }
        "path" => {
            let start = point_arg(&args, 2)?;
            let end = point_arg(&args, 5)?;
            let nav = NavMesh::build(&mesh, &config).map_err(|err| err.to_string())?;
            let path = nav.find_path(start, end).map_err(|err| err.to_string())?;
            for point in &path.points {
                println!("{:.6} {:.6} {:.6}", point[0], point[1], point[2]);
            }
            println!("cost {:.6}", path.cost);
            println!("polys {}", path.polys.len());
            Ok(())
        }
        "raycast" => {
            let start = point_arg(&args, 2)?;
            let end = point_arg(&args, 5)?;
            let nav = NavMesh::build(&mesh, &config).map_err(|err| err.to_string())?;
            let hit = nav.raycast(start, end).map_err(|err| err.to_string())?;
            println!("hit {}", hit.hit);
            println!("t {:.6}", hit.t);
            println!(
                "point {:.6} {:.6} {:.6}",
                hit.point[0], hit.point[1], hit.point[2]
            );
            println!(
                "normal {:.6} {:.6} {:.6}",
                hit.normal[0], hit.normal[1], hit.normal[2]
            );
            println!("visited {}", hit.visited.len());
            Ok(())
        }
        other => Err(format!("unknown subcommand '{other}'")),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("torogao-nav: {message}");
            ExitCode::FAILURE
        }
    }
}
