//! Author the toon contract textures from a
//! `torogao-toontex/1` spec document (see
//! [`torogao_render3d::toonauthor`]).
//!
//! Usage:
//!   render3d-toon-texgen --spec SPEC.json --out DIR
//!
//! Writes `packed.rgba`, `ramp.rgba`, `face_sdf.rgba`,
//! `sphere.rgba` (and `params.rgba` when the spec
//! authors per-ID params) into DIR in the contract's
//! raw `.rgba` fixture format — the same files
//! `ToonImage::load_rgba` reads — and prints each
//! texture's dimensions and SHA-256. Running the tool
//! twice on the same spec produces byte-identical
//! files; the printed hashes are the witness.

use std::path::PathBuf;
use std::process::ExitCode;

use torogao_render3d::compare::sha256_hex;
use torogao_render3d::toon::ToonImage;
use torogao_render3d::toonauthor::data_from_bytes;

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let Some(spec) = arg_value(&args, "--spec") else {
        eprintln!("usage: render3d-toon-texgen --spec SPEC.json --out DIR");
        return ExitCode::FAILURE;
    };
    let Some(out) = arg_value(&args, "--out") else {
        eprintln!("missing --out DIR");
        return ExitCode::FAILURE;
    };
    if let Err(error) = run(&spec, &out) {
        eprintln!("render3d-toon-texgen: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run(spec: &str, out: &str) -> Result<(), torogao_render3d::RenderError> {
    let bytes = std::fs::read(spec)?;
    let data = data_from_bytes(&bytes)?;
    let textures = &data.textures;
    textures.validate()?;
    let out_dir = PathBuf::from(out);
    std::fs::create_dir_all(&out_dir)?;
    let mut named: Vec<(&str, &ToonImage)> = vec![
        ("packed", &textures.packed),
        ("ramp", &textures.ramp),
        ("face_sdf", &textures.face_sdf),
        ("sphere", &textures.sphere),
    ];
    if let Some(params) = &textures.params {
        named.push(("params", params));
    }
    for (name, image) in named {
        std::fs::write(out_dir.join(format!("{name}.rgba")), &image.rgba)?;
        println!(
            "{name} {}x{} sha256 {}",
            image.width,
            image.height,
            sha256_hex(&image.rgba)
        );
    }
    Ok(())
}
