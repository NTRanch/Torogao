//! `vat-bake` — bake a frozen `torogao-motion-clip/2`
//! document into a skeletal TRS cache texture (the VAT
//! family's bone/cache texture form) plus its bake manifest,
//! per the H6 law (clip hash in the manifest, quantization
//! recorded as the loss, re-bake on edit).
//!
//! Usage:
//!   vat-bake [--freeze-hash <hex>] <clip.json> <out-dir>
//!
//! Writes `<clip-name>.vat.bin` and `<clip-name>.manifest.json`
//! into `<out-dir>` and prints one OK line carrying both
//! SHA-256s, so a twin bake can be compared byte for byte
//! without eyeballing files. The texture is a skeletal TRS
//! cache texture, not a per-vertex VAT; skinning is the
//! consumer's side of the contract.

use std::io::Write as _;
use std::process::ExitCode;

use torogao_format::vat::{bake_clip, sha256_hex};

fn write_file(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = std::fs::File::create(path)
        .map_err(|error| format!("{}: create: {error}", path.display()))?;
    file.write_all(bytes)
        .map_err(|error| format!("{}: write: {error}", path.display()))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut freeze_hash: Option<String> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--freeze-hash" => {
                i += 1;
                match args.get(i) {
                    Some(value) => freeze_hash = Some(value.clone()),
                    None => {
                        eprintln!("usage: vat-bake [--freeze-hash <hex>] <clip.json> <out-dir>");
                        return ExitCode::from(2);
                    }
                }
            }
            other => positional.push(other.to_string()),
        }
        i += 1;
    }
    if positional.len() != 2 {
        eprintln!("usage: vat-bake [--freeze-hash <hex>] <clip.json> <out-dir>");
        return ExitCode::from(2);
    }
    let (clip_path, out_dir) = (&positional[0], &positional[1]);
    let clip_bytes = match std::fs::read(clip_path) {
        Ok(bytes) => bytes,
        Err(error) => {
            println!("ERR {clip_path} TG-VAT-READ: {error}");
            return ExitCode::FAILURE;
        }
    };
    let bake = match bake_clip(&clip_bytes, freeze_hash.as_deref()) {
        Ok(bake) => bake,
        Err(error) => {
            println!("ERR {clip_path} {error}");
            return ExitCode::FAILURE;
        }
    };
    let clip_name = bake
        .manifest
        .get("clip_name")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("clip")
        .to_string();
    let out = std::path::Path::new(out_dir);
    if let Err(error) = std::fs::create_dir_all(out) {
        println!("ERR {out_dir} TG-VAT-WRITE: {error}");
        return ExitCode::FAILURE;
    }
    let bin_path = out.join(format!("{clip_name}.vat.bin"));
    let manifest_path = out.join(format!("{clip_name}.manifest.json"));
    let manifest_bytes = bake.manifest_bytes();
    if let Err(error) = write_file(&bin_path, &bake.texture) {
        println!("ERR {error}");
        return ExitCode::FAILURE;
    }
    if let Err(error) = write_file(&manifest_path, manifest_bytes.as_bytes()) {
        println!("ERR {error}");
        return ExitCode::FAILURE;
    }
    println!(
        "OK {} texture={} texture_sha256={} manifest_sha256={} clip_sha256={}",
        bin_path.display(),
        bake.texture.len(),
        bake.texture_sha256,
        sha256_hex(manifest_bytes.as_bytes()),
        sha256_hex(&clip_bytes),
    );
    ExitCode::SUCCESS
}
