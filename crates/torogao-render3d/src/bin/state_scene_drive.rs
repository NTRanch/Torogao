//! render3d-state-scene: the production-consumption drive for
//! `torogao-motion-state/1` (animation-parity AP-08).
//!
//! Loads a scene manifest (JSON) naming two or more characters,
//! each with a frozen state set, its registry clips, and a trace
//! script; sequences every character through the state layer's
//! own `StatePlayer` in lockstep under one scene clock; and
//! prints the per-frame trace lines plus per-character and
//! whole-scene digests. The scene composition itself (which
//! characters, which frame count) is manifest data — all state
//! sequencing, blending, and triggering is the state layer's,
//! never re-implemented here.
//!
//! Modes:
//! - (default) evaluate once and print the trace.
//! - `--twin`: evaluate twice from fresh players; the two
//!   whole-scene traces must be byte-identical or the drive
//!   exits 1 with the first diverging frame named.
//! - `--strip-selects`: drop every `select` directive from the
//!   scripts before evaluation (the override-removal control:
//!   the scene digest must measurably change).
//!
//! Exit codes: 0 = evaluated (and twin-identical when asked);
//! 1 = twin divergence; 2 = the scene refused or failed to load
//! (the typed refusal is printed by name).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::Value;
use sha2::{Digest, Sha256};
use torogao_format::FormatClipEngine;
use torogao_format::motion_state::{
    StatePlayer, parse_script, parse_state_set, run_script, trace_digest, trace_lines,
    validate_state_set,
};

/// Manifest characters ceiling (a scene, not a crowd sim).
const CHARACTERS_MAX: usize = 8;
/// Script / document byte ceiling per file (1 MiB).
const FILE_BYTES_MAX: usize = 1 << 20;

/// One character's loaded scene inputs.
struct Character {
    name: String,
    state_bytes: Vec<u8>,
    script_text: String,
    clip_bytes: Vec<Vec<u8>>,
}

fn read_capped(path: &Path) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if bytes.len() > FILE_BYTES_MAX {
        return Err(format!(
            "{} is {} bytes, over the {FILE_BYTES_MAX} byte cap",
            path.display(),
            bytes.len()
        ));
    }
    Ok(bytes)
}

fn load_scene(scene_dir: &Path) -> Result<Vec<Character>, String> {
    let manifest_bytes = read_capped(&scene_dir.join("scene.json"))?;
    let manifest: Value = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| format!("scene.json is not JSON: {e}"))?;
    let entries = manifest
        .get("characters")
        .and_then(Value::as_array)
        .ok_or_else(|| "scene.json carries no characters array".to_string())?;
    if entries.is_empty() || entries.len() > CHARACTERS_MAX {
        return Err(format!(
            "scene declares {} characters; must be 1..={CHARACTERS_MAX}",
            entries.len()
        ));
    }
    let mut characters = Vec::with_capacity(entries.len());
    for entry in entries {
        let get = |key: &str| -> Result<String, String> {
            entry
                .get(key)
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| format!("a character entry carries no {key:?} string"))
        };
        let name = get("name")?;
        let state_bytes = read_capped(&scene_dir.join(get("state")?))?;
        let script_text = String::from_utf8(read_capped(&scene_dir.join(get("script")?))?)
            .map_err(|e| format!("script for {name:?} is not UTF-8: {e}"))?;
        let clip_list = entry
            .get("clips")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("character {name:?} carries no clips array"))?;
        let mut clip_bytes = Vec::with_capacity(clip_list.len());
        for clip in clip_list {
            let rel = clip
                .as_str()
                .ok_or_else(|| format!("character {name:?} has a non-string clip path"))?;
            clip_bytes.push(read_capped(&scene_dir.join(rel))?);
        }
        characters.push(Character {
            name,
            state_bytes,
            script_text,
            clip_bytes,
        });
    }
    Ok(characters)
}

/// Drops `select` directives (the override-removal control).
fn strip_selects(script_text: &str) -> String {
    script_text
        .lines()
        .filter(|line| {
            let code = line.split('#').next().unwrap_or("").trim();
            !code.split_whitespace().any(|tok| tok == "select")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Evaluates the whole scene once; returns (summary lines,
/// per-frame scene lines, scene digest).
fn evaluate(
    characters: &[Character],
    strip: bool,
) -> Result<(Vec<String>, Vec<String>, String), String> {
    let mut summary = Vec::new();
    let mut per_character_lines: Vec<Vec<String>> = Vec::with_capacity(characters.len());
    let mut frames_expected: Option<u64> = None;
    for character in characters {
        let report = validate_state_set(&FormatClipEngine, &character.state_bytes)
            .map_err(|e| format!("state set for {:?} refuses: {e}", character.name))?;
        let set = parse_state_set(&FormatClipEngine, &character.state_bytes)
            .map_err(|e| format!("state set for {:?} does not parse: {e}", character.name))?;
        summary.push(format!(
            "character {} set={} layers={} states={} transitions={} parameters={} clips={} freeze={}",
            character.name,
            report.name,
            report.layers,
            report.states,
            report.transitions,
            report.parameters,
            report.clips,
            report.freeze_sha256.as_deref().unwrap_or("<unfrozen>"),
        ));
        let script_text = if strip {
            strip_selects(&character.script_text)
        } else {
            character.script_text.clone()
        };
        let script = parse_script(&script_text, &set)
            .map_err(|e| format!("script for {:?} refuses: {e}", character.name))?;
        match frames_expected {
            None => frames_expected = Some(script.frames),
            Some(n) if n != script.frames => {
                return Err(format!(
                    "script for {:?} declares {} frames, the scene clock is {n}",
                    character.name, script.frames
                ));
            }
            _ => {}
        }
        let clip_refs: Vec<&[u8]> = character.clip_bytes.iter().map(Vec::as_slice).collect();
        let mut player = StatePlayer::load(&FormatClipEngine, set, &clip_refs)
            .map_err(|e| format!("player for {:?} refuses: {e}", character.name))?;
        let samples = run_script(&mut player, &script)
            .map_err(|e| format!("run for {:?} refuses: {e}", character.name))?;
        summary.push(format!(
            "character {} trace_digest={}",
            character.name,
            trace_digest(&samples)
        ));
        per_character_lines.push(trace_lines(&samples));
    }
    let frames = frames_expected.unwrap_or(0) as usize;
    let mut scene_lines = Vec::with_capacity(frames);
    for frame in 0..frames {
        let mut line = format!("scene f={frame}");
        for (index, lines) in per_character_lines.iter().enumerate() {
            line.push_str(&format!(" | {} {}", characters[index].name, lines[frame]));
        }
        scene_lines.push(line);
    }
    let digest = Sha256::digest(scene_lines.join("\n").as_bytes());
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    Ok((summary, scene_lines, hex))
}

fn run() -> Result<i32, String> {
    let mut scene_dir: Option<PathBuf> = None;
    let mut twin = false;
    let mut strip = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--scene" => {
                let value = args.next().ok_or("--scene needs a directory")?;
                scene_dir = Some(PathBuf::from(value));
            }
            "--twin" => twin = true,
            "--strip-selects" => strip = true,
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    let scene_dir =
        scene_dir.ok_or("usage: render3d-state-scene --scene <dir> [--twin] [--strip-selects]")?;
    let characters = load_scene(&scene_dir)?;
    let (summary, scene_lines, digest) = evaluate(&characters, strip)?;
    for line in &summary {
        println!("{line}");
    }
    for line in &scene_lines {
        println!("{line}");
    }
    println!(
        "scene frames={} characters={} digest={}",
        scene_lines.len(),
        characters.len(),
        digest
    );
    if twin {
        let (_, twin_lines, twin_digest) = evaluate(&characters, strip)?;
        if twin_digest != digest || twin_lines != scene_lines {
            let frame = scene_lines
                .iter()
                .zip(twin_lines.iter())
                .position(|(a, b)| a != b)
                .unwrap_or(usize::MAX);
            eprintln!("TWIN DIVERGED at frame {frame}: {digest} vs {twin_digest}");
            return Ok(1);
        }
        println!("TWIN PASS scene digest identical across two fresh evaluations");
    }
    Ok(0)
}

fn main() -> ExitCode {
    match run() {
        Ok(0) => ExitCode::SUCCESS,
        Ok(code) => ExitCode::from(code as u8),
        Err(error) => {
            eprintln!("render3d-state-scene: {error}");
            ExitCode::from(2)
        }
    }
}
