//! blendanim — the torogao bench's native driver.
//!
//! Every bench conversion, evaluation and gate decision runs
//! here, outside Blender; `tools/blender/torogao_bench/
//! bridge.py` marshals Blender state for it (it carries no
//! conversion semantics). Run with no arguments for the
//! command list.

use std::process::ExitCode;

use serde_json::Value;
use torogao_blendanim::convert;
use torogao_blendanim::doc;
use torogao_blendanim::fcurve;
use torogao_blendanim::glb;
use torogao_blendanim::neutral::{FCurveDoc, SceneDoc};

fn read_json(path: &str) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("cannot parse {path}: {e}"))
}

fn write_json(path: &str, value: &Value) -> Result<(), String> {
    let text = serde_json::to_string(value).map_err(|e| format!("cannot serialise output: {e}"))?;
    std::fs::write(path, text).map_err(|e| format!("cannot write {path}: {e}"))
}

fn read_scene(path: &str) -> Result<SceneDoc, String> {
    let value = read_json(path)?;
    serde_json::from_value(value).map_err(|e| format!("bad scene document: {e}"))
}

fn binding(glb_path: &str) -> Result<glb::RigBinding, String> {
    let loaded = glb::load_glb(std::path::Path::new(glb_path)).map_err(|r| r.0)?;
    glb::RigBinding::from_glb(&loaded).map_err(|r| r.0)
}

struct Opts {
    positional: Vec<String>,
    flags: std::collections::BTreeMap<String, String>,
}

fn parse_opts(args: &[String]) -> Opts {
    let mut opts = Opts {
        positional: Vec::new(),
        flags: Default::default(),
    };
    let mut i = 0;
    while i < args.len() {
        if args[i].starts_with("--") && i + 1 < args.len() {
            opts.flags
                .insert(args[i][2..].to_string(), args[i + 1].clone());
            i += 2;
        } else {
            opts.positional.push(args[i].clone());
            i += 1;
        }
    }
    opts
}

fn flag<'a>(opts: &'a Opts, name: &str) -> Result<&'a str, String> {
    opts.flags
        .get(name)
        .map(String::as_str)
        .ok_or_else(|| format!("missing --{name}"))
}

fn loop_flag(opts: &Opts) -> Result<Option<(i64, i64)>, String> {
    match opts.flags.get("loop") {
        None => Ok(None),
        Some(text) => {
            let (a, b) = text
                .split_once(',')
                .ok_or_else(|| "bad --loop, want START,END".to_string())?;
            Ok(Some((
                a.parse().map_err(|_| "bad --loop start".to_string())?,
                b.parse().map_err(|_| "bad --loop end".to_string())?,
            )))
        }
    }
}

/// `blendanim eval-oracle <spec.json> <out.json>` — evaluate
/// every curve of an oracle spec at its frames, natively;
/// the bridge's `oracle` mode produces the Blender side of
/// the same shape.
fn eval_oracle(args: &[String]) -> Result<(), String> {
    let spec = read_json(&args[0])?;
    let frames: Vec<f64> =
        serde_json::from_value(spec.get("frames").cloned().ok_or("spec has no frames")?)
            .map_err(|e| format!("bad frames: {e}"))?;
    let mut values = Vec::new();
    for curve_value in spec
        .get("curves")
        .and_then(Value::as_array)
        .ok_or("spec has no curves")?
    {
        let curve: FCurveDoc =
            serde_json::from_value(curve_value.clone()).map_err(|e| format!("bad curve: {e}"))?;
        let mut row = Vec::new();
        for frame in &frames {
            row.push(fcurve::evaluate(&curve, *frame).map_err(|r| r.0)?);
        }
        values.push(Value::Array(
            row.iter().map(|v| serde_json::json!(v)).collect(),
        ));
    }
    write_json(&args[1], &serde_json::json!({ "values": values }))
}

/// `blendanim settle <scene.json> <out.json>` — settle the
/// active and key actions' Bezier handles to the segment
/// thirds; prints the moved count.
fn settle(args: &[String]) -> Result<(), String> {
    let mut scene = read_scene(&args[0])?;
    let mut moved = 0usize;
    let targets: Vec<String> = [
        scene
            .animation
            .as_ref()
            .and_then(|a| a.active_action.clone()),
        scene.body.as_ref().and_then(|b| b.key_action.clone()),
    ]
    .into_iter()
    .flatten()
    .collect();
    for action in &mut scene.actions {
        if targets.contains(&action.name) {
            moved += convert::settle_handles_thirds(action);
        }
    }
    let text = serde_json::to_string(&scene).map_err(|e| format!("cannot serialise scene: {e}"))?;
    std::fs::write(&args[1], text).map_err(|e| format!("cannot write {}: {e}", args[1]))?;
    println!("{}", serde_json::json!({"handles_moved": moved}));
    Ok(())
}

/// `blendanim action-to-clip --scene S --glb G --name N
/// --rig HEX --session S [--loop A,B] [--actor A] --out C`
fn action_to_clip(args: &[String]) -> Result<(), String> {
    let opts = parse_opts(args);
    let scene = read_scene(flag(&opts, "scene")?)?;
    let binding = binding(flag(&opts, "glb")?)?;
    let (document, notes) = convert::action_to_clip(
        &scene,
        &binding,
        flag(&opts, "name")?,
        flag(&opts, "rig")?,
        flag(&opts, "session")?,
        loop_flag(&opts)?,
        opts.flags
            .get("actor")
            .map(String::as_str)
            .unwrap_or("converter"),
    )
    .map_err(|r| r.0)?;
    doc::write_document(&document, std::path::Path::new(flag(&opts, "out")?)).map_err(|r| r.0)?;
    println!("{}", serde_json::json!({"notes": notes}));
    Ok(())
}

/// `blendanim clip-to-action --clip C --scene S --glb G
/// [--name N] --out B`
fn clip_to_action(args: &[String]) -> Result<(), String> {
    let opts = parse_opts(args);
    let document =
        doc::load_document(std::path::Path::new(flag(&opts, "clip")?)).map_err(|r| r.0)?;
    let scene = read_scene(flag(&opts, "scene")?)?;
    let binding = binding(flag(&opts, "glb")?)?;
    let build = convert::clip_to_action(
        &document,
        &scene,
        &binding,
        opts.flags.get("name").map(String::as_str),
    )
    .map_err(|r| r.0)?;
    let text = serde_json::to_string(&build).map_err(|e| format!("cannot serialise build: {e}"))?;
    std::fs::write(flag(&opts, "out")?, text).map_err(|e| format!("cannot write output: {e}"))?;
    println!("{}", serde_json::json!({"actions": build.actions.len()}));
    Ok(())
}

/// `blendanim census --glb G` — the A10.2-shape GLB census.
fn census(args: &[String]) -> Result<(), String> {
    let opts = parse_opts(args);
    let path = flag(&opts, "glb")?;
    let loaded = glb::load_glb(std::path::Path::new(path)).map_err(|r| r.0)?;
    let census = glb::census_glb(&loaded, path).map_err(|r| r.0)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&census)
            .map_err(|e| format!("cannot serialise census: {e}"))?
    );
    Ok(())
}

/// `blendanim rig-binding --glb G` — the rig binding facts.
fn rig_binding(args: &[String]) -> Result<(), String> {
    let opts = parse_opts(args);
    let binding = binding(flag(&opts, "glb")?)?;
    println!(
        "{}",
        serde_json::json!({
            "root_joint": binding.root_joint,
            "joints": binding.joint_names.len(),
            "morph_targets": binding.morph_names.len(),
            "rest_translation": binding.rest_translation[&binding.root_joint],
        })
    );
    Ok(())
}

fn parse_pair(text: &str, what: &str) -> Result<(i64, i64), String> {
    let (a, b) = text
        .split_once(',')
        .ok_or_else(|| format!("bad {what}, want START,END"))?;
    Ok((
        a.parse().map_err(|_| format!("bad {what} start"))?,
        b.parse().map_err(|_| format!("bad {what} end"))?,
    ))
}

/// `blendanim nla-eval --scene S --frames A,B --out F` —
/// evaluate the scene's animation stacks natively over a
/// frame range; the output is a SampleDoc, interchangeable
/// with the bridge's sampled one.
fn nla_eval(args: &[String]) -> Result<(), String> {
    let opts = parse_opts(args);
    let scene = read_scene(flag(&opts, "scene")?)?;
    let (start, end) = parse_pair(flag(&opts, "frames")?, "--frames")?;
    let mut frames = Vec::new();
    for frame in start..=end {
        let pose = torogao_blendanim::nla::evaluate_pose(&scene, frame as f64).map_err(|r| r.0)?;
        let bones = pose
            .rotations
            .iter()
            .zip(&pose.locations)
            .map(|((name, quat), (_, loc))| {
                serde_json::json!({
                    "name": name,
                    "basis_quat": quat,
                    "basis_translation": loc,
                    "prop_quat": quat,
                    "location": loc,
                })
            })
            .collect::<Vec<_>>();
        frames.push(serde_json::json!({
            "frame": frame,
            "bones": bones,
            "morphs": pose.morphs,
        }));
    }
    let doc = serde_json::json!({
        "format": "torogao-blend-anim-samples/1",
        "frames": frames,
    });
    let text = serde_json::to_string(&doc).map_err(|e| format!("cannot serialise samples: {e}"))?;
    std::fs::write(flag(&opts, "out")?, text).map_err(|e| format!("cannot write output: {e}"))?;
    Ok(())
}

/// `blendanim flatten-nla --scene S --glb G --name N
/// --rig HEX --session S --range A,B [--loop A,B]
/// [--actor A] --out C` — the evaluated flatten with the
/// pose from the native NLA evaluator.
fn flatten_nla(args: &[String]) -> Result<(), String> {
    let opts = parse_opts(args);
    let scene = read_scene(flag(&opts, "scene")?)?;
    let binding = binding(flag(&opts, "glb")?)?;
    let range = parse_pair(flag(&opts, "range")?, "--range")?;
    let loop_range = match opts.flags.get("loop") {
        None => None,
        Some(text) => Some(parse_pair(text, "--loop")?),
    };
    let document = torogao_blendanim::nla::flatten_from_nla(
        &scene,
        &binding,
        flag(&opts, "name")?,
        flag(&opts, "rig")?,
        flag(&opts, "session")?,
        range.0,
        range.1,
        loop_range,
        opts.flags
            .get("actor")
            .map(String::as_str)
            .unwrap_or("converter"),
    )
    .map_err(|r| r.0)?;
    doc::write_document(&document, std::path::Path::new(flag(&opts, "out")?)).map_err(|r| r.0)?;
    Ok(())
}

/// `blendanim flatten-samples --scene S --samples F
/// --glb G --name N --rig HEX --session S [--loop A,B]
/// [--actor A] --out C` — the evaluated flatten with the
/// pose from bridge samples.
fn flatten_samples(args: &[String]) -> Result<(), String> {
    let opts = parse_opts(args);
    let scene = read_scene(flag(&opts, "scene")?)?;
    let samples_text = std::fs::read_to_string(flag(&opts, "samples")?)
        .map_err(|e| format!("cannot read samples: {e}"))?;
    let samples: torogao_blendanim::neutral::SampleDoc =
        serde_json::from_str(&samples_text).map_err(|e| format!("bad samples: {e}"))?;
    let binding = binding(flag(&opts, "glb")?)?;
    let document = convert::flatten_from_samples(
        &scene,
        &samples,
        &binding,
        flag(&opts, "name")?,
        flag(&opts, "rig")?,
        flag(&opts, "session")?,
        loop_flag(&opts)?,
        opts.flags
            .get("actor")
            .map(String::as_str)
            .unwrap_or("converter"),
    )
    .map_err(|r| r.0)?;
    doc::write_document(&document, std::path::Path::new(flag(&opts, "out")?)).map_err(|r| r.0)?;
    Ok(())
}

/// `blendanim clip-to-pose --clip C --scene S --glb G
/// --out B` — the pose-asset build document for a
/// one-frame clip.
fn clip_to_pose(args: &[String]) -> Result<(), String> {
    let opts = parse_opts(args);
    let document =
        doc::load_document(std::path::Path::new(flag(&opts, "clip")?)).map_err(|r| r.0)?;
    let scene = read_scene(flag(&opts, "scene")?)?;
    let binding = binding(flag(&opts, "glb")?)?;
    let build = convert::clip_to_pose_asset(&document, &scene, &binding).map_err(|r| r.0)?;
    let text = serde_json::to_string(&build).map_err(|e| format!("cannot serialise build: {e}"))?;
    std::fs::write(flag(&opts, "out")?, text).map_err(|e| format!("cannot write output: {e}"))?;
    Ok(())
}

const USAGE: &str = "\
blendanim — the torogao bench's native driver

  eval-oracle <spec.json> <out.json>
      Evaluate an oracle spec's curves natively (the
      bridge's oracle mode produces the Blender side).
  settle <scene.json> <out.json>
      Settle the active/key actions' Bezier handles to the
      segment thirds; prints the moved count.
  action-to-clip --scene S --glb G --name N --rig HEX
      --session S [--loop A,B] [--actor A] --out C
      Convert the scene's active action (+ key action) to a
      working torogao-motion-clip/2 document.
  clip-to-action --clip C --scene S --glb G [--name N]
      --out B
      Build the bridge build document for a clip.
  census --glb G
      The A10.2-shape GLB census.
  nla-eval --scene S --frames A,B --out F
      Evaluate the scene's animation stacks natively over
      a frame range (a SampleDoc, interchangeable with the
      bridge's sampled one).
  flatten-nla --scene S --glb G --name N --rig HEX
      --session S --range A,B [--loop A,B] [--actor A]
      --out C
      The evaluated flatten with the pose from the native
      NLA evaluator.
  rig-binding --glb G
      The rig binding facts (root joint, census counts).
  gate-h2 --lana G --hierarchy H --format-golden D
      --bench-golden D --workdir W --blender B
      --motion-clip-check M --bench-dir D
      [--repo-root R]
      The H2 rung gate, end to end.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprint!("{USAGE}");
        return ExitCode::from(2);
    }
    let result = match args[0].as_str() {
        "eval-oracle" if args.len() == 3 => eval_oracle(&args[1..]),
        "settle" if args.len() == 3 => settle(&args[1..]),
        "action-to-clip" => action_to_clip(&args[1..]),
        "clip-to-action" => clip_to_action(&args[1..]),
        "nla-eval" => nla_eval(&args[1..]),
        "flatten-nla" => flatten_nla(&args[1..]),
        "flatten-samples" => flatten_samples(&args[1..]),
        "clip-to-pose" => clip_to_pose(&args[1..]),
        "census" => census(&args[1..]),
        "rig-binding" => rig_binding(&args[1..]),
        "gate-h2" => torogao_blendanim::gate::gate_h2(&args[1..]),
        _ => {
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("blendanim: {message}");
            ExitCode::FAILURE
        }
    }
}
