//! env-set-convert — the thin adapter of the env-set
//! reconciliation (2026-12-10): an env-set geometry
//! package (blosm's or any producer's) in, an `env-set/2`
//! scene document out, with the declared survey rig
//! baked in as ordinary data.
//!
//! Usage:
//!   env-set-convert --package DIR --out FILE
//!   env-set-convert --pieces FILE --out FILE
//!
//! `--package` verifies the package against its
//! manifest before converting (fail-closed, like the
//! loader). `--pieces` takes a bare geometry document
//! (either legacy format string) with no manifest to
//! verify against. The conversion is deterministic:
//! the same package converts to byte-identical output.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use torogao_render3d::envpkg::{EnvPackage, load_env_package, survey_document};
use torogao_render3d::envset::parse_geometry_document;

fn fail(msg: &str) -> ExitCode {
    eprintln!("env-set-convert: {msg}");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut package: Option<PathBuf> = None;
    let mut pieces: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--package" => {
                i += 1;
                package = args.get(i).map(PathBuf::from);
            }
            "--pieces" => {
                i += 1;
                pieces = args.get(i).map(PathBuf::from);
            }
            "--out" => {
                i += 1;
                out = args.get(i).map(PathBuf::from);
            }
            other => return fail(&format!("unknown argument \"{other}\"")),
        }
        i += 1;
    }
    let out = match out {
        Some(o) => o,
        None => return fail("usage: env-set-convert (--package DIR | --pieces FILE) --out FILE"),
    };
    let pkg = match (package, pieces) {
        (Some(dir), None) => match load_env_package(&dir) {
            Ok(p) => p,
            Err(e) => return fail(&e.to_string()),
        },
        (None, Some(file)) => match load_bare_pieces(&file) {
            Ok(p) => p,
            Err(e) => return fail(&e),
        },
        _ => return fail("usage: env-set-convert (--package DIR | --pieces FILE) --out FILE"),
    };
    let document = match survey_document(&pkg) {
        Ok(d) => d,
        Err(e) => return fail(&e.to_string()),
    };
    if let Err(e) = std::fs::write(&out, format!("{document}\n")) {
        return fail(&format!("cannot write {}: {e}", out.display()));
    }
    println!(
        "env-set-convert: {} ({} pieces) -> {} (env-set/2, survey rig baked in)",
        pkg.env_id,
        pkg.pieces.len(),
        out.display()
    );
    ExitCode::SUCCESS
}

fn load_bare_pieces(file: &Path) -> Result<EnvPackage, String> {
    let bytes = std::fs::read(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let parsed = parse_geometry_document(&bytes).map_err(|e| e.to_string())?;
    Ok(EnvPackage {
        env_id: parsed.env_id,
        manifest_sha256: String::new(),
        pieces_sha256: String::new(),
        pieces: parsed.pieces,
    })
}
