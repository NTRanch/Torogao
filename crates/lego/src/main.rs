//! The `lego` command line — the crate's code surface as a tool.
//!
//! ```text
//! lego convert --mesh M.obj --out P.txt [--brick-size X,Y,Z]
//!              [--resolution R] [--brick-layers F]
//!              [--rotation X,Y,Z] [--allow-open-mesh]
//! lego brick --out B.obj [--stud-segments N]
//! ```
//!
//! Exit codes: 0 success; 2 a named contract refusal (bad mesh, bad
//! parameters, unclosed mesh under the strict contract, …); 1 usage
//! or I/O failure. Refusals print their name and reason to stderr.

use std::process::ExitCode;

use lego::{BrickDims, Params, brick_mesh, convert, parse_obj, write_placements};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(summary) => {
            println!("{summary}");
            ExitCode::SUCCESS
        }
        Err((code, message)) => {
            eprintln!("error: {message}");
            ExitCode::from(code)
        }
    }
}

type CliError = (u8, String);

fn usage() -> CliError {
    (
        1,
        "usage: lego convert --mesh M.obj --out P.txt [--brick-size X,Y,Z] \
         [--resolution R] [--brick-layers F] [--rotation X,Y,Z] [--allow-open-mesh]\n\
         \x20      lego brick --out B.obj [--stud-segments N]"
            .to_string(),
    )
}

fn run(args: &[String]) -> Result<String, CliError> {
    let Some((cmd, rest)) = args.split_first() else {
        return Err(usage());
    };
    match cmd.as_str() {
        "convert" => run_convert(rest),
        "brick" => run_brick(rest),
        _ => Err(usage()),
    }
}

fn flag_value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|w| w[0] == name)
        .map(|w| w[1].as_str())
}

fn has_flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn parse_vec3(text: &str) -> Option<[f64; 3]> {
    let parts: Vec<&str> = text.split(',').collect();
    if parts.len() != 3 {
        return None;
    }
    let mut out = [0.0; 3];
    for (i, part) in parts.iter().enumerate() {
        out[i] = part.parse().ok()?;
    }
    Some(out)
}

fn run_convert(args: &[String]) -> Result<String, CliError> {
    let mesh_path = flag_value(args, "--mesh").ok_or_else(usage)?;
    let out_path = flag_value(args, "--out").ok_or_else(usage)?;
    let mut params = Params::default();
    if let Some(text) = flag_value(args, "--brick-size") {
        params.brick_size = parse_vec3(text)
            .ok_or_else(|| (1, format!("bad --brick-size {text:?} (want X,Y,Z)")))?;
    }
    if let Some(text) = flag_value(args, "--resolution") {
        params.resolution = text
            .parse()
            .map_err(|_| (1, format!("bad --resolution {text:?}")))?;
    }
    if let Some(text) = flag_value(args, "--brick-layers") {
        params.brick_layers = text
            .parse()
            .map_err(|_| (1, format!("bad --brick-layers {text:?}")))?;
    }
    if let Some(text) = flag_value(args, "--rotation") {
        params.rotation =
            parse_vec3(text).ok_or_else(|| (1, format!("bad --rotation {text:?} (want X,Y,Z)")))?;
    }
    if has_flag(args, "--allow-open-mesh") {
        params.require_closed = false;
    }

    let text = std::fs::read_to_string(mesh_path)
        .map_err(|e| (1, format!("cannot read {mesh_path}: {e}")))?;
    let mesh = parse_obj(&text).map_err(|e| (2, format!("obj: {e}")))?;
    let conversion = convert(&mesh, &params).map_err(|e| (2, format!("convert: {e}")))?;
    let out = write_placements(&conversion, &params);
    std::fs::write(out_path, out).map_err(|e| (1, format!("cannot write {out_path}: {e}")))?;
    Ok(format!(
        "converted {} placements ({} candidates tested, {} open edges, pitch {:?}) -> {out_path}",
        conversion.placements.len(),
        conversion.report.candidates_tested,
        conversion.report.open_edges,
        conversion.report.pitch,
    ))
}

fn run_brick(args: &[String]) -> Result<String, CliError> {
    let out_path = flag_value(args, "--out").ok_or_else(usage)?;
    let mut dims = BrickDims::default();
    if let Some(text) = flag_value(args, "--stud-segments") {
        dims.stud_segments = text
            .parse()
            .map_err(|_| (1, format!("bad --stud-segments {text:?}")))?;
    }
    let mesh = brick_mesh(&dims).map_err(|e| (2, format!("brick: {e}")))?;
    let mut out = String::new();
    for p in &mesh.positions {
        out.push_str(&format!("v {:.6} {:.6} {:.6}\n", p[0], p[1], p[2]));
    }
    out.push_str("vt 0.000000 0.000000\n");
    for t in &mesh.triangles {
        out.push_str(&format!("f {}/1 {}/1 {}/1\n", t[0] + 1, t[1] + 1, t[2] + 1));
    }
    std::fs::write(out_path, out).map_err(|e| (1, format!("cannot write {out_path}: {e}")))?;
    Ok(format!(
        "brick: {} vertices, {} triangles -> {out_path}",
        mesh.positions.len(),
        mesh.triangles.len()
    ))
}
