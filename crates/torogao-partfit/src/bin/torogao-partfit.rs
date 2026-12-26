//! torogao-partfit — the by-hand surface for torogao-partfit.
//!
//! Usage:
//!   torogao-partfit <source.png> <part.png> [more parts...]
//!                   [--cap 0.10] [--landmarks <file>]
//!
//! Prints one row per part: recovered scale, rotation in degrees,
//! shift, and the measured residual. A landmarks file routes the
//! named parts through landmark placement instead of pixel
//! registration; its lines are:
//!
//!   <part-file-name> <px>,<py>:<sx>,<sy> [<px>,<py>:<sx>,<sy> ...]
//!
//! with (px,py) a point in the part image and (sx,sy) the
//! matching point in the source illustration. Exit status is
//! non-zero if any part fails; failures are printed, never
//! hidden.

use std::collections::HashMap;
use std::process::ExitCode;
use torogao_partfit::{Image, Placement, landmark_residual, place_from_landmarks, register};

fn load(path: &str) -> Result<Image, String> {
    let img = image::open(path)
        .map_err(|e| format!("{path}: {e}"))?
        .to_rgba8();
    let (w, h) = img.dimensions();
    let data = img
        .pixels()
        .map(|p| [p[0], p[1], p[2], p[3]])
        .collect::<Vec<_>>();
    Ok(Image { w, h, data })
}

/// Landmark correspondences by part name: (part point, source
/// point) pairs.
type LandmarkMap = HashMap<String, Vec<([f64; 2], [f64; 2])>>;

fn parse_landmarks(text: &str) -> Result<LandmarkMap, String> {
    let mut map = HashMap::new();
    for (lineno, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split_whitespace();
        let name = fields
            .next()
            .ok_or_else(|| format!("landmarks line {}: empty", lineno + 1))?;
        let mut pairs = Vec::new();
        for field in fields {
            let (p, q) = field
                .split_once(':')
                .ok_or_else(|| format!("landmarks line {}: bad pair '{field}'", lineno + 1))?;
            let point = |s: &str| -> Result<[f64; 2], String> {
                let (x, y) = s
                    .split_once(',')
                    .ok_or_else(|| format!("landmarks line {}: bad point '{s}'", lineno + 1))?;
                Ok([
                    x.parse().map_err(|_| format!("bad number '{x}'"))?,
                    y.parse().map_err(|_| format!("bad number '{y}'"))?,
                ])
            };
            pairs.push((point(p)?, point(q)?));
        }
        map.insert(name.to_string(), pairs);
    }
    Ok(map)
}

struct Args {
    paths: Vec<String>,
    cap: f64,
    landmarks: Option<String>,
}

fn parse_args() -> Result<Args, String> {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let mut out = Args {
        paths: Vec::new(),
        cap: 0.10,
        landmarks: None,
    };
    let mut i = 0;
    while i < raw.len() {
        match raw[i].as_str() {
            "--cap" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--cap needs a value".to_string())?;
                out.cap = v
                    .parse()
                    .map_err(|_| format!("--cap: '{v}' is not a number"))?;
                if out.cap <= 0.0 {
                    return Err("--cap needs a positive number".to_string());
                }
            }
            "--landmarks" => {
                i += 1;
                out.landmarks = Some(
                    raw.get(i)
                        .ok_or_else(|| "--landmarks needs a file path".to_string())?
                        .clone(),
                );
            }
            other => out.paths.push(other.to_string()),
        }
        i += 1;
    }
    if out.paths.len() < 2 {
        return Err(
            "usage: torogao-partfit <source.png> <part.png> [more parts...] [--cap 0.10] [--landmarks <file>]"
                .to_string(),
        );
    }
    Ok(out)
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let landmarks = match &args.landmarks {
        Some(path) => match std::fs::read_to_string(path) {
            Ok(text) => match parse_landmarks(&text) {
                Ok(m) => m,
                Err(e) => {
                    eprintln!("{e}");
                    return ExitCode::FAILURE;
                }
            },
            Err(e) => {
                eprintln!("{path}: {e}");
                return ExitCode::FAILURE;
            }
        },
        None => HashMap::new(),
    };
    let source = match load(&args.paths[0]) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "{:<24} {:>7} {:>9} {:>9} {:>9} {:>12}  route",
        "part", "scale", "rot_deg", "dx", "dy", "residual"
    );
    let mut failed = false;
    for part_path in &args.paths[1..] {
        let name = part_path.rsplit('/').next().unwrap_or(part_path);
        let part = match load(part_path) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("{e}");
                failed = true;
                continue;
            }
        };
        if let Some(pairs) = landmarks.get(name) {
            match place_from_landmarks(pairs) {
                Ok(pl) => print_row(name, &pl, landmark_residual(&pl, pairs), "landmarks"),
                Err(e) => {
                    eprintln!("{name}: {e}");
                    failed = true;
                }
            }
            continue;
        }
        match register(&source, &part, args.cap) {
            Ok(reg) => print_row(name, &reg.placement, reg.residual, "fft+descent"),
            Err(e) => {
                eprintln!("{name}: {e}");
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn print_row(name: &str, pl: &Placement, residual: f64, route: &str) {
    println!(
        "{:<24} {:>7.4} {:>9.3} {:>9.2} {:>9.2} {:>12.6}  {}",
        name,
        pl.scale,
        pl.angle.to_degrees(),
        pl.dx,
        pl.dy,
        residual,
        route
    );
}
