//! torogao-sprite-motion-census: the torogao-side census cross-check
//! binary for the separation landing (pax/sprite-motion-separation-20261219).
//!
//! Exposes the two evaluation verbs of the Leg-4 census gate —
//! `sample` (fractional `between` sampling of a clips file) and
//! `guide-eval` (open-track guide curve evaluation) — over torogao's
//! own sprite-motion core copy, with output shapes identical to the
//! Qompass-side CLI verbs, so the independent Python reference
//! (`ref_check.py`, written from the RE-2 spec formulas only) checks
//! this tree's implementation against the same vectors the Leg-4
//! gate used: the real Run clip (2,254 channel values) and the real
//! Ruby guide (779 points). Thin wiring only; all semantics live in
//! `sprite-motion-core`.

use std::io::Write;
use std::process::ExitCode;

use sprite_motion_core::freeze::clip_from_value;
use sprite_motion_core::guide::{curve_value, parse_guide};
use sprite_motion_core::json::{self, Value};
use sprite_motion_core::pose::{self, Clip};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let stdout = std::io::stdout();
    let mut lock = stdout.lock();
    let result = match args.first().map(String::as_str) {
        Some("sample") => cmd_sample(&args[1..], &mut lock),
        Some("guide-eval") => cmd_guide_eval(&args[1..], &mut lock),
        _ => Err(
            "usage: torogao-sprite-motion-census (sample <clips.json> --frame <i> \
             --progress <f> [--no-loop] | guide-eval <guide.json> --channel <id> --t <seconds>)"
                .to_string(),
        ),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("torogao-sprite-motion-census: {e}");
            ExitCode::FAILURE
        }
    }
}

fn read_json_file(path: &str) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?;
    json::parse(&text).map_err(|e| format!("parse {path}: {e}"))
}

/// The loose clips-document reading the CLI performs: a clip object
/// or an array of clip objects, with `start`/`end`/`blend` defaulted
/// from the frames array when absent.
// Frame counts and indices in sprite-motion documents are far below
// 2^52, so the usize -> f64 casts in this file are exact.
#[allow(clippy::cast_precision_loss)]
fn loose_clips(value: &Value) -> Result<Vec<Clip>, String> {
    let items: Vec<&Value> = match value {
        Value::Arr(items) => items.iter().collect(),
        Value::Obj(_) => vec![value],
        _ => return Err("clip document must be a clip object or an array of clips".to_string()),
    };
    let mut clips = Vec::with_capacity(items.len());
    for item in items {
        let mut pairs: Vec<(String, Value)> = match item {
            Value::Obj(pairs) => pairs.clone(),
            _ => return Err("each clip must be an object".to_string()),
        };
        let frames_len = pairs
            .iter()
            .find(|(k, _)| k == "frames")
            .and_then(|(_, v)| v.as_arr())
            .map_or(0, <[Value]>::len);
        for (key, default) in [
            ("start", 0.0),
            ("end", frames_len.saturating_sub(1) as f64),
            ("blend", 0.0),
        ] {
            if !pairs.iter().any(|(k, _)| k == key) {
                pairs.push((key.to_string(), Value::Num(default)));
            }
        }
        clips.push(clip_from_value(&Value::Obj(pairs)).map_err(|e| e.to_string())?);
    }
    Ok(clips)
}

#[allow(clippy::cast_precision_loss)]
fn cmd_sample(args: &[String], stdout: &mut dyn Write) -> Result<(), String> {
    let mut clips: Option<Vec<Clip>> = None;
    let mut frame: Option<usize> = None;
    let mut progress: Option<f64> = None;
    let mut loop_ = true;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--frame" => {
                frame = Some(
                    args.get(i + 1)
                        .ok_or("sample: --frame expects an index")?
                        .parse()
                        .map_err(|_| "sample: --frame is not an index".to_string())?,
                );
                i += 2;
            }
            "--progress" => {
                progress = Some(
                    args.get(i + 1)
                        .ok_or("sample: --progress expects a number")?
                        .parse()
                        .map_err(|_| "sample: --progress is not a number".to_string())?,
                );
                i += 2;
            }
            "--no-loop" => {
                loop_ = false;
                i += 1;
            }
            path if clips.is_none() => {
                clips = Some(loose_clips(&read_json_file(path)?)?);
                i += 1;
            }
            other => return Err(format!("sample: unknown argument {other}")),
        }
    }
    let clips = clips.ok_or("sample: a clips file is required")?;
    let clip = clips.first().ok_or("sample: no clips in the input")?;
    let frame = frame.ok_or("sample: --frame is required")?;
    let progress = progress.ok_or("sample: --progress is required")?;
    if !progress.is_finite() || !(0.0..=1.0).contains(&progress) {
        return Err("sample: --progress must lie in [0, 1]".into());
    }
    let sampled = pose::between(clip, frame, progress, loop_);
    let channels: Vec<Value> = sampled.iter().map(|v| Value::Num(*v)).collect();
    let _ = writeln!(
        stdout,
        "{}",
        json::write_compact(&Value::Obj(vec![
            ("clip".to_string(), Value::Str(clip.name.clone())),
            ("frame".to_string(), Value::Num(frame as f64)),
            ("progress".to_string(), Value::Num(progress)),
            ("pose".to_string(), Value::Arr(channels)),
        ]))
    );
    Ok(())
}

fn cmd_guide_eval(args: &[String], stdout: &mut dyn Write) -> Result<(), String> {
    let input = args
        .first()
        .ok_or_else(|| "guide-eval expects <guide.json>".to_string())?;
    let text = std::fs::read_to_string(input).map_err(|e| format!("read {input}: {e}"))?;
    let guide = parse_guide(&text).map_err(|e| e.to_string())?;
    let mut channel: Option<u8> = None;
    let mut t: Option<f64> = None;
    let mut i = 1;
    while i < args.len() {
        let value = args
            .get(i + 1)
            .ok_or_else(|| format!("guide-eval: {} expects a value", args[i]))?;
        match args[i].as_str() {
            "--channel" => {
                channel = Some(
                    value
                        .parse()
                        .map_err(|_| "guide-eval: --channel is not an id".to_string())?,
                );
            }
            "--t" => {
                t = Some(
                    value
                        .parse()
                        .map_err(|_| "guide-eval: --t is not a number".to_string())?,
                );
            }
            other => return Err(format!("guide-eval: unknown option {other}")),
        }
        i += 2;
    }
    let channel = channel.ok_or("guide-eval: --channel is required")?;
    let t = t.ok_or("guide-eval: --t is required")?;
    if !t.is_finite() {
        return Err("guide-eval: --t must be finite".into());
    }
    let curve = guide
        .channels
        .iter()
        .find(|(id, _)| *id == channel)
        .ok_or_else(|| format!("guide-eval: guide has no channel {channel}"))?;
    let value = curve_value(&curve.1.keys, t);
    let _ = writeln!(
        stdout,
        "{}",
        json::write_compact(&Value::Obj(vec![
            ("channel".to_string(), Value::Num(f64::from(channel))),
            ("t".to_string(), Value::Num(t)),
            ("value".to_string(), Value::Num(value)),
        ]))
    );
    Ok(())
}
