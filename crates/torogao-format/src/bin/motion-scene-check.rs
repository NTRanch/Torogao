//! `motion-scene-check` — the gate tool for
//! `torogao-motion-scene/1` documents (AP-08a / AP-08b).
//!
//! Usage:
//!   motion-scene-check <scene>...
//!       Validate each scene file; one line per file; exit 1
//!       if any refuses.
//!   motion-scene-check --freeze <compiler> <band> <scene>
//!       Freeze one working scene and print its canonical text.
//!   motion-scene-check --canonical <scene>
//!       Print the canonical form (the bytes the hash covers).
//!   motion-scene-check --trace <scene> <script> <doc>...
//!       Load the scene with its state sets and clips (each
//!       `<doc>` is classified by its `format` stamp), run the
//!       script, print the per-frame scene trace and digest.
//!   motion-scene-check --twin <scene> <script> <doc>...
//!       As --trace, evaluated twice from fresh players; exit 1
//!       naming the first diverging frame unless identical.
//!   motion-scene-check --help | -h
//!
//! Exit codes: 0 ok; 1 refusal or twin divergence; 2 usage or
//! I/O error.

use std::process::ExitCode;

use serde_json::Value;
use torogao_format::FormatClipEngine;
use torogao_format::motion_clip::canonical_bytes;
use torogao_format::motion_scene::{
    ScenePlayer, SceneResult, freeze_scene_document, parse_scene, parse_scene_script,
    run_scene_script, scene_trace_digest, scene_trace_lines,
};
use torogao_format::motion_state::MOTION_STATE_FORMAT;

const USAGE: &str = "usage: motion-scene-check [--freeze <compiler> <band> | --canonical | --trace <script> | --twin <script>] <scene> [<doc>...]";

/// Per-file byte cap for the hand surface (16 MiB).
const FILE_BYTES_MAX: u64 = 16 << 20;

fn read(path: &str) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{path}: {e}"))?;
    if meta.len() > FILE_BYTES_MAX {
        return Err(format!(
            "{path}: {} bytes, over the {FILE_BYTES_MAX} cap",
            meta.len()
        ));
    }
    std::fs::read(path).map_err(|e| format!("{path}: {e}"))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("--help" | "-h") if args.len() == 1 => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Some("--freeze") if args.len() == 4 => freeze(&args[1], &args[2], &args[3]),
        Some("--canonical") if args.len() == 2 => canonical(&args[1]),
        Some("--trace") if args.len() >= 4 => trace(&args[1], &args[2], &args[3..], false),
        Some("--twin") if args.len() >= 4 => trace(&args[1], &args[2], &args[3..], true),
        Some(flag) if flag.starts_with("--") => Err(USAGE.to_string()),
        Some(_) => return validate(&args),
        None => Err(USAGE.to_string()),
    };
    match result {
        Ok(code) => code,
        Err(message) => {
            eprintln!("motion-scene-check: {message}");
            ExitCode::from(2)
        }
    }
}

fn validate(paths: &[String]) -> ExitCode {
    let mut failed = false;
    for path in paths {
        let outcome = read(path).map(|bytes| parse_scene(&FormatClipEngine, &bytes));
        match outcome {
            Ok(Ok(scene)) => println!(
                "OK {path} name={} characters={} parameters={} cues={} freeze={}",
                scene.name,
                scene.characters.len(),
                scene.parameters.len(),
                scene.cues.len(),
                scene.freeze_sha256.as_deref().unwrap_or("-")
            ),
            Ok(Err(error)) => {
                println!("REFUSE {path} {error}");
                failed = true;
            }
            Err(error) => {
                println!("ERROR {error}");
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn json(path: &str) -> Result<Value, String> {
    serde_json::from_slice(&read(path)?).map_err(|e| format!("{path}: not JSON: {e}"))
}

fn freeze(compiler: &str, band: &str, path: &str) -> Result<ExitCode, String> {
    match freeze_scene_document(&FormatClipEngine, &json(path)?, compiler, band) {
        Ok(frozen) => {
            println!("{}", torogao_format::jsonfmt::to_d_json(&frozen));
            Ok(ExitCode::SUCCESS)
        }
        Err(error) => {
            println!("REFUSE {path} {error}");
            Ok(ExitCode::from(1))
        }
    }
}

fn canonical(path: &str) -> Result<ExitCode, String> {
    println!("{}", canonical_bytes(&json(path)?));
    Ok(ExitCode::SUCCESS)
}

/// Document bytes, one entry per file.
type DocBytes = Vec<Vec<u8>>;

/// Splits `<doc>...` into state-set and clip bytes by stamp.
fn classify(paths: &[String]) -> Result<(DocBytes, DocBytes), String> {
    let mut sets = Vec::new();
    let mut clips = Vec::new();
    for path in paths {
        let bytes = read(path)?;
        let stamp: Value =
            serde_json::from_slice(&bytes).map_err(|e| format!("{path}: not JSON: {e}"))?;
        if stamp.get("format").and_then(Value::as_str) == Some(MOTION_STATE_FORMAT) {
            sets.push(bytes);
        } else {
            clips.push(bytes);
        }
    }
    Ok((sets, clips))
}

fn evaluate(
    scene_bytes: &[u8],
    script_text: &str,
    sets: &[Vec<u8>],
    clips: &[Vec<u8>],
) -> SceneResult<(Vec<String>, String)> {
    let scene = parse_scene(&FormatClipEngine, scene_bytes)?;
    let script = parse_scene_script(script_text, &scene)?;
    let set_refs: Vec<&[u8]> = sets.iter().map(Vec::as_slice).collect();
    let clip_refs: Vec<&[u8]> = clips.iter().map(Vec::as_slice).collect();
    let mut player = ScenePlayer::load(&FormatClipEngine, scene, &set_refs, &clip_refs)?;
    let frames = run_scene_script(&mut player, &script)?;
    Ok((scene_trace_lines(&frames), scene_trace_digest(&frames)))
}

fn trace(scene: &str, script: &str, docs: &[String], twin: bool) -> Result<ExitCode, String> {
    let scene_bytes = read(scene)?;
    let script_text =
        String::from_utf8(read(script)?).map_err(|e| format!("{script}: not UTF-8: {e}"))?;
    let (sets, clips) = classify(docs)?;
    let (lines, digest) = match evaluate(&scene_bytes, &script_text, &sets, &clips) {
        Ok(run) => run,
        Err(error) => {
            println!("REFUSE {scene} {error}");
            return Ok(ExitCode::from(1));
        }
    };
    for line in &lines {
        println!("{line}");
    }
    println!("scene frames={} digest={digest}", lines.len());
    if !twin {
        return Ok(ExitCode::SUCCESS);
    }
    let (twin_lines, twin_digest) = evaluate(&scene_bytes, &script_text, &sets, &clips)
        .map_err(|e| format!("twin evaluation refused after the first passed: {e}"))?;
    if twin_digest != digest || twin_lines != lines {
        let frame = lines.iter().zip(&twin_lines).position(|(a, b)| a != b);
        println!("TWIN DIVERGED at frame {frame:?}: {digest} vs {twin_digest}");
        return Ok(ExitCode::from(1));
    }
    println!("TWIN PASS digest identical across two fresh evaluations");
    Ok(ExitCode::SUCCESS)
}
