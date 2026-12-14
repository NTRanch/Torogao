//! torogao-clip-sim — the conditioning tier's
//! measurement tool: cosine similarity between two
//! images' CLIP-ViT-H embeddings (penultimate tokens,
//! mean-pooled), computed by the estate's own vision
//! encoder — the same encoder the reference-conditioning
//! path consumes, so the structural check measures with
//! the mechanism's own ruler.
//!
//! Usage:
//!   torogao-clip-sim --vision <clip_vision.safetensors>
//!       --a <image.png> --b <image.png>
//!       [--device cpu|cuda]
//!
//! Prints one JSON object: {"a": ..., "b": ...,
//! "cosine": ...}. Estate-generated frames only; the
//! tool measures, it does not generate.

use std::path::PathBuf;
use std::process::ExitCode;

use candle_core::{Device, Tensor};
use torogao_gen::clip_vision::ClipVisionH;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(line) => {
            println!("{line}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("torogao-clip-sim: {e}");
            ExitCode::from(2)
        }
    }
}

/// Read a `--name value` flag from the argument list.
fn flag(args: &[String], name: &str) -> Result<String, String> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == name {
            return iter
                .next()
                .cloned()
                .ok_or_else(|| format!("flag {name} needs a value"));
        }
    }
    Err(format!("missing required flag {name}"))
}

/// Mean-pool an embed's token axis and flatten to a
/// vector: (1, tokens, dim) -> (dim,).
fn pooled(embed: &Tensor) -> Result<Tensor, Box<dyn std::error::Error>> {
    Ok(embed.mean(1)?.reshape(embed.dim(2)?)?)
}

/// Cosine similarity of two equal-length vectors, in f64.
fn cosine(a: &Tensor, b: &Tensor) -> Result<f64, Box<dyn std::error::Error>> {
    let a = pooled(a)?.to_vec1::<f32>()?;
    let b = pooled(b)?.to_vec1::<f32>()?;
    if a.len() != b.len() || a.is_empty() {
        return Err(format!("embed widths disagree: {} vs {}", a.len(), b.len()).into());
    }
    let mut dot = 0.0f64;
    let mut norm_a = 0.0f64;
    let mut norm_b = 0.0f64;
    for (x, y) in a.iter().zip(b.iter()) {
        dot += f64::from(*x) * f64::from(*y);
        norm_a += f64::from(*x) * f64::from(*x);
        norm_b += f64::from(*y) * f64::from(*y);
    }
    if norm_a <= 0.0 || norm_b <= 0.0 {
        return Err("an embed has zero norm; refusing to divide".into());
    }
    Ok(dot / (norm_a.sqrt() * norm_b.sqrt()))
}

fn run(args: &[String]) -> Result<String, Box<dyn std::error::Error>> {
    let vision_path = PathBuf::from(flag(args, "--vision")?);
    let a_path = PathBuf::from(flag(args, "--a")?);
    let b_path = PathBuf::from(flag(args, "--b")?);
    let device = match flag(args, "--device").as_deref() {
        Ok("cpu") => Device::Cpu,
        Ok("cuda") | Err(_) => Device::cuda_if_available(0)?,
        Ok(other) => return Err(format!("unknown --device {other:?}").into()),
    };
    let vision = ClipVisionH::load(&vision_path, &device)?;
    let a = vision.embed(&a_path)?;
    let b = vision.embed(&b_path)?;
    let cosine = cosine(&a, &b)?;
    Ok(serde_json::json!({
        "a": a_path.display().to_string(),
        "b": b_path.display().to_string(),
        "cosine": cosine,
    })
    .to_string())
}
