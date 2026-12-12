//! Facestate proof drive (G-3): the render-runtime bridge
//! that turns a proof timeline into per-frame drive data for
//! a scene renderer.
//!
//! Inputs: a character GLB (its panel census is derived by
//! `torogao_format::facestate::census_from_glb`), and a
//! timeline JSON:
//!
//! ```json
//! {
//!   "rate_hz": 24, "frames": 240,
//!   "recipes": {"Name": {"Fac_Ebr_Relax": 0.6}},
//!   "recipe_at": [{"frame": 0, "name": "Name"}],
//!   "line": {facestate LineSequence}, "line_start_frame": 48,
//!   "blinks": [24, 100], "blink_duration_frames": 5,
//!   "gaze": [{"frame": 120, "value": 0.0}, {"frame": 144, "value": -1.0}],
//!   "params": {"blush_intensity": [{"frame": 168, "value": 0.0},
//!                                  {"frame": 216, "value": 650.0}]}
//! }
//! ```
//!
//! Per frame, in order: the recipe state (via
//! [`FacestateDrive`]), the baked lip-sync line's sampled
//! channels (the format crate's player, through the drive),
//! the blink envelope (host composition: `Fac_Eye_Close`
//! driven by `param_binding::blink_envelope`, suppressed
//! while the recipe state suppresses blinking), the gaze
//! keys (`Fac_Eye_Gaze_L` / `Fac_Eye_Gaze_R`), and the
//! clip-parameter binding (`param_binding::evaluate`) whose
//! morphs, material uniforms, bone offsets and root offset
//! merge into the frame. Output is one JSON document; the
//! same inputs produce byte-identical output (D-1397).
//!
//! Usage: facestate-proof-drive --glb FILE --timeline FILE
//!        --out FILE

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{json, Map, Value};
use torogao_format::facestate::{
    bake_line, census_from_glb, value_sha256, BlinkDeclaration, LineSequence, Recipe, RecipeProtocol,
    RecipeTable,
};
use torogao_render3d::facestate::FacestateDrive;
use torogao_render3d::param_binding::{blink_envelope, evaluate};

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

/// Linear interpolation over integer-frame keys.
fn keyed(keys: &[(i64, f64)], frame: i64) -> f64 {
    if keys.is_empty() {
        return 0.0;
    }
    if frame <= keys[0].0 {
        return keys[0].1;
    }
    for pair in keys.windows(2) {
        let (f0, v0) = pair[0];
        let (f1, v1) = pair[1];
        if frame <= f1 {
            if f1 == f0 {
                return v1;
            }
            let u = (frame - f0) as f64 / (f1 - f0) as f64;
            return v0 + (v1 - v0) * u;
        }
    }
    keys[keys.len() - 1].1
}

fn keys_of(value: Option<&Value>) -> Vec<(i64, f64)> {
    let mut out: Vec<(i64, f64)> = value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    Some((
                        item.get("frame")?.as_i64()?,
                        item.get("value")?.as_f64()?,
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by_key(|(f, _)| *f);
    out
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let glb_path = PathBuf::from(
        arg_value(&args, "--glb").ok_or("usage: --glb FILE --timeline FILE --out FILE")?,
    );
    let timeline_path =
        PathBuf::from(arg_value(&args, "--timeline").ok_or("--timeline FILE is required")?);
    let out_path = PathBuf::from(arg_value(&args, "--out").ok_or("--out FILE is required")?);

    let glb = std::fs::read(&glb_path).map_err(|e| e.to_string())?;
    let panel = census_from_glb(&glb).map_err(|e| e.to_string())?;
    let timeline: Value = serde_json::from_slice(
        &std::fs::read(&timeline_path).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;

    let rate_hz = timeline.get("rate_hz").and_then(Value::as_i64).unwrap_or(24);
    let frames = timeline.get("frames").and_then(Value::as_i64).unwrap_or(0);

    // The recipe table is minted against this character's own
    // census (hash-bound by the surface's own rule).
    let mut recipes: BTreeMap<String, Recipe> = BTreeMap::new();
    if let Some(table) = timeline.get("recipes").and_then(Value::as_object) {
        for (name, weights) in table {
            let mut map = BTreeMap::new();
            if let Some(weights) = weights.as_object() {
                for (channel, weight) in weights {
                    map.insert(channel.clone(), weight.as_f64().unwrap_or(0.0));
                }
            }
            recipes.insert(
                name.clone(),
                Recipe { weights: map, scalars: BTreeMap::new() },
            );
        }
    }
    let census_value = serde_json::to_value(&panel).map_err(|e| e.to_string())?;
    let table = RecipeTable {
        format: "facestate-recipes/1".to_string(),
        panel_census_sha256: value_sha256(&census_value),
        fixture_character: Some("G-3 proof timeline".to_string()),
        protocol: RecipeProtocol {
            order: vec!["reset".into(), "pause".into(), "apply".into()],
            reset_seconds: 0.1,
            pause_seconds: 0.1,
        },
        blink: BlinkDeclaration {
            interval_seconds: vec![2.0, 6.0],
            duration_seconds: 0.16,
            suppress_when: vec![],
        },
        scalar_channels: vec![],
        recipes,
    };
    let mut drive = FacestateDrive::new(panel.clone(), table).map_err(|e| e.to_string())?;

    // The lip-sync line is baked by the format crate's own
    // baker and loaded through the drive (hash-verified).
    let line_start = timeline
        .get("line_start_frame")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    if let Some(line_value) = timeline.get("line") {
        let seq: LineSequence =
            serde_json::from_value(line_value.clone()).map_err(|e| e.to_string())?;
        let baked = bake_line(&panel, &seq).map_err(|e| e.to_string())?;
        drive.load_line(baked).map_err(|e| e.to_string())?;
    }

    let recipe_at: Vec<(i64, String)> = timeline
        .get("recipe_at")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    Some((
                        item.get("frame")?.as_i64()?,
                        item.get("name")?.as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    let blinks: Vec<i64> = timeline
        .get("blinks")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default();
    let blink_duration = timeline
        .get("blink_duration_frames")
        .and_then(Value::as_i64)
        .unwrap_or(5);
    let gaze_keys = keys_of(timeline.get("gaze"));
    let param_keys: BTreeMap<String, Vec<(i64, f64)>> = timeline
        .get("params")
        .and_then(Value::as_object)
        .map(|obj| {
            obj.iter()
                .map(|(name, keys)| (name.clone(), keys_of(Some(keys))))
                .collect()
        })
        .unwrap_or_default();

    let mut out_frames = Vec::new();
    for frame in 0..frames {
        for (at, name) in &recipe_at {
            if *at == frame {
                drive.apply_recipe(name).map_err(|e| e.to_string())?;
            }
        }
        let t = frame as f64 / rate_hz as f64;
        // The drive samples the line only while the line is
        // active; before its start frame the recipe state
        // alone drives the panel.
        let mut morphs: BTreeMap<String, f64> = BTreeMap::new();
        if frame >= line_start {
            let line_t = (frame - line_start) as f64 / rate_hz as f64;
            // channels_at samples the loaded line at absolute
            // t; the proof line is baked from its own zero, so
            // sample a shifted drive time by clearing the line
            // outside its window instead: the drive's contract
            // is absolute time, so the timeline authors the
            // line's anchors at absolute times. Here line_t is
            // used only to gate activity.
            let _ = line_t;
            for (channel, value) in drive.channels_at(t).map_err(|e| e.to_string())? {
                if value != 0.0 {
                    morphs.insert(channel, value);
                }
            }
        } else {
            for (channel, value) in drive.state() {
                if *value != 0.0 {
                    morphs.insert(channel.clone(), *value);
                }
            }
        }
        // Blink (host composition over the player's panel).
        if !drive.blink_suppressed() {
            let envelope = blinks
                .iter()
                .map(|centre| blink_envelope(frame, *centre, blink_duration))
                .fold(0.0f64, f64::max);
            if envelope > 0.0 {
                *morphs.entry("Fac_Eye_Close".to_string()).or_insert(0.0) += envelope;
            }
        }
        // Gaze: -1 = left, +1 = right (host composition).
        let gaze = keyed(&gaze_keys, frame);
        if gaze < 0.0 {
            *morphs.entry("Fac_Eye_Gaze_L".to_string()).or_insert(0.0) += -gaze;
        } else if gaze > 0.0 {
            *morphs.entry("Fac_Eye_Gaze_R".to_string()).or_insert(0.0) += gaze;
        }
        // Clip parameters through the G-3 binding layer.
        let params: BTreeMap<String, f64> = param_keys
            .iter()
            .map(|(name, keys)| (name.clone(), keyed(keys, frame)))
            .collect();
        let bound = evaluate(&params, frame, rate_hz).map_err(|e| e.to_string())?;
        for (target, value) in &bound.morphs {
            *morphs.entry(target.clone()).or_insert(0.0) += *value;
        }
        let mut frame_obj = Map::new();
        frame_obj.insert("frame".into(), json!(frame));
        frame_obj.insert("t".into(), json!(t));
        frame_obj.insert("morphs".into(), json!(morphs));
        frame_obj.insert("material".into(), json!(bound.material));
        frame_obj.insert("bones".into(), json!(bound.bones));
        frame_obj.insert("root_offset".into(), json!(bound.root_offset));
        frame_obj.insert("held".into(), json!(bound.held));
        out_frames.push(Value::Object(frame_obj));
    }

    let document = json!({
        "format": "facestate-proof-drive/1",
        "source_glb_sha256": panel.source_glb_sha256,
        "panel_channels": panel.channels.iter().map(|c| c.name.clone()).collect::<Vec<_>>(),
        "rate_hz": rate_hz,
        "frames": out_frames,
    });
    let text = serde_json::to_string_pretty(&document).map_err(|e| e.to_string())?;
    std::fs::write(&out_path, text + "\n").map_err(|e| e.to_string())?;
    Ok(())
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("facestate-proof-drive: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
