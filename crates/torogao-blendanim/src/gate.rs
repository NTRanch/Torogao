//! The H2 rung gate, ported natively from `gates/h2_gate.py`.
//!
//! The gate drives Blender only through the semantics-free
//! bridge (`tools/blender/torogao_bench/bridge.py`); every
//! conversion, evaluation and verdict is native. The report
//! shape matches the Python gate's `gate_report.json`
//! (gates G0–G7 plus measurements) so a re-run diffs against
//! the banked golden report; two measurements are new with
//! the port and named as such (`nla_route_max_delta`, the
//! native NLA evaluator's agreement with the sampled
//! flatten, and the twin-render equality the retired
//! `h2_render.py` used to check separately, recorded as
//! gate TWIN).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use torogao_runtime::clip_eval::Clip;

use crate::convert;
use crate::doc;
use crate::glb;
use crate::neutral::{SampleDoc, SceneDoc};
use crate::nla;

const SESSION: &str = "h2-gate-20261127";
const BAND: f64 = 1e-6;
const FREEZE_COMPILER: &str = "torogao-format motion_clip h0 (2026-11-27)";
const FREEZE_BAND: &str = "tier2-1e-6";
const CLIP_NAME: &str = "lana/bench/h2_battery_wave";

struct Report {
    gates: BTreeMap<String, Value>,
    measurements: Map<String, Value>,
}

impl Report {
    fn record(&mut self, gate: &str, ok: bool, detail: String) {
        println!(
            "GATE {gate} {} — {detail}",
            if ok { "PASS" } else { "FAIL" }
        );
        self.gates.insert(
            gate.to_string(),
            serde_json::json!({"pass": ok, "detail": detail}),
        );
    }
    fn measure(&mut self, name: &str, value: Value) {
        self.measurements.insert(name.to_string(), value);
    }
}

struct Cfg {
    lana: PathBuf,
    hierarchy: PathBuf,
    format_golden: PathBuf,
    workdir: PathBuf,
    blender: PathBuf,
    motion_clip_check: PathBuf,
    bench_dir: PathBuf,
}

fn parse_cfg(args: &[String]) -> Result<Cfg, String> {
    let mut flags: BTreeMap<String, String> = BTreeMap::new();
    let mut i = 0;
    while i + 1 < args.len() + 1 && i < args.len() {
        if args[i].starts_with("--") && i + 1 < args.len() {
            flags.insert(args[i][2..].to_string(), args[i + 1].clone());
            i += 2;
        } else {
            i += 1;
        }
    }
    let get = |name: &str| -> Result<PathBuf, String> {
        flags
            .get(name)
            .map(PathBuf::from)
            .ok_or_else(|| format!("missing --{name}"))
    };
    Ok(Cfg {
        lana: get("lana")?,
        hierarchy: get("hierarchy")?,
        format_golden: get("format-golden")?,
        workdir: get("workdir")?,
        blender: get("blender")?,
        motion_clip_check: get("motion-clip-check")?,
        bench_dir: get("bench-dir")?,
    })
}

fn run_bridge(cfg: &Cfg, mode: &str, spec: &Value, tag: &str) -> Result<Value, String> {
    let spec_path = cfg.workdir.join(format!("spec_{tag}.json"));
    let result_path = cfg.workdir.join(format!("result_{tag}.json"));
    std::fs::write(&spec_path, serde_json::to_string(spec).unwrap())
        .map_err(|e| format!("cannot write spec: {e}"))?;
    let bridge = cfg.bench_dir.join("bridge.py");
    let output = Command::new(&cfg.blender)
        .args([
            "-b",
            "-Y",
            "--offline-mode",
            "-noaudio",
            "-P",
            bridge.to_str().ok_or("bad bridge path")?,
            "--",
            mode,
            spec_path.to_str().ok_or("bad spec path")?,
            result_path.to_str().ok_or("bad result path")?,
        ])
        .output()
        .map_err(|e| format!("cannot run blender: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail: Vec<&str> = stderr.lines().rev().take(6).collect();
        return Err(format!(
            "bridge mode {mode} failed: {}",
            tail.into_iter().rev().collect::<Vec<_>>().join(" | ")
        ));
    }
    let text = std::fs::read_to_string(&result_path)
        .map_err(|e| format!("bridge mode {mode} wrote no result: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("bridge mode {mode} result unparsable: {e}"))
}

fn freeze(cfg: &Cfg, src: &Path, dst: &Path) -> Result<Value, String> {
    let output = Command::new(&cfg.motion_clip_check)
        .args([
            "--freeze",
            FREEZE_COMPILER,
            FREEZE_BAND,
            src.to_str().ok_or("bad src path")?,
        ])
        .output()
        .map_err(|e| format!("cannot run motion-clip-check: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "freeze failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    std::fs::write(dst, &output.stdout).map_err(|e| format!("cannot write frozen doc: {e}"))?;
    serde_json::from_slice(&output.stdout).map_err(|e| format!("frozen doc unparsable: {e}"))
}

fn validate(cfg: &Cfg, path: &Path) -> (bool, String) {
    match Command::new(&cfg.motion_clip_check).arg(path).output() {
        Ok(output) => {
            let msg = if output.stderr.is_empty() {
                String::from_utf8_lossy(&output.stdout).trim().to_string()
            } else {
                String::from_utf8_lossy(&output.stderr).trim().to_string()
            };
            (output.status.success(), msg)
        }
        Err(e) => (false, format!("cannot run motion-clip-check: {e}")),
    }
}

fn read_scene(path: &Path) -> Result<SceneDoc, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("bad scene document {}: {e}", path.display()))
}

fn read_samples(path: &Path) -> Result<SampleDoc, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("bad samples {}: {e}", path.display()))
}

fn quat_normalized(q: [f64; 4]) -> [f64; 4] {
    let len = (q.iter().map(|c| c * c).sum::<f64>()).sqrt();
    if len == 0.0 {
        return q;
    }
    [q[0] / len, q[1] / len, q[2] / len, q[3] / len]
}

fn quat_max_diff(a: [f64; 4], b: [f64; 4]) -> f64 {
    let dot: f64 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
    let b = if dot < 0.0 {
        [-b[0], -b[1], -b[2], -b[3]]
    } else {
        b
    };
    a.iter()
        .zip(&b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f64::max)
}

/// G0's digest pins, extracted from the Rust test source
/// itself (never transcribed): `golden("name").digest(0, N),
/// "hex"`.
fn extract_pins(source: &str) -> Vec<(String, u64, String)> {
    // The Python gate's regex, matched literally:
    // golden("NAME").digest(0, TICKS),\s*"HEX" — the digest
    // call must follow the golden call immediately, so a
    // bare golden("name") elsewhere never mispairs.
    let mut pins = Vec::new();
    let mut rest = source;
    while let Some(pos) = rest.find("golden(\"") {
        rest = &rest[pos + 8..];
        let Some(end) = rest.find("\")") else { break };
        let name = rest[..end].to_string();
        let after = &rest[end + 2..];
        let Some(after) = after.strip_prefix(".digest(0, ") else {
            rest = after;
            continue;
        };
        let Some(tend) = after.find(')') else { break };
        let Ok(ticks) = after[..tend].trim().parse::<u64>() else {
            rest = &after[tend + 1..];
            continue;
        };
        let after = &after[tend + 1..];
        let Some(after) = after.strip_prefix(',') else {
            rest = after;
            continue;
        };
        let after = after.trim_start();
        let Some(after) = after.strip_prefix('"') else {
            rest = after;
            continue;
        };
        let Some(qend) = after.find('"') else { break };
        let digest = after[..qend].to_string();
        if digest.len() == 64 && digest.chars().all(|c| c.is_ascii_hexdigit()) {
            pins.push((name, ticks, digest));
        }
        rest = &after[qend + 1..];
    }
    pins
}

fn gate_g0(cfg: &Cfg, report: &mut Report) -> bool {
    // The pins are read from the Rust test source itself:
    // golden_dir/../../../.. + torogao-runtime/tests/
    // clip_eval.rs, exactly as the Python gate derived it.
    let test_rs = cfg
        .format_golden
        .join("..")
        .join("..")
        .join("..")
        .join("..")
        .join("torogao-runtime")
        .join("tests")
        .join("clip_eval.rs");
    let source = match std::fs::read_to_string(&test_rs) {
        Ok(text) => text,
        Err(e) => {
            report.record(
                "G0",
                false,
                format!("could not read {}: {e}", test_rs.display()),
            );
            return false;
        }
    };
    let pins = extract_pins(&source);
    if pins.len() < 3 {
        report.record(
            "G0",
            false,
            format!("could not extract digest pins from {}", test_rs.display()),
        );
        return false;
    }
    for (name, ticks, pin) in &pins {
        let mut path = cfg.format_golden.join(format!("{name}.clip.json"));
        if !path.exists() {
            path = cfg.format_golden.join(format!("{name}.json"));
        }
        if !path.exists() {
            report.record("G0", false, format!("golden {name} not found"));
            return false;
        }
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) => {
                report.record("G0", false, format!("cannot read golden: {e}"));
                return false;
            }
        };
        let clip = match Clip::from_text(&text) {
            Ok(clip) => clip,
            Err(r) => {
                report.record("G0", false, format!("golden {name}: {}", r.message));
                return false;
            }
        };
        let got = clip.digest(0, *ticks);
        report.measure(&format!("digest_{name}"), Value::String(got.clone()));
        if got != *pin {
            report.record("G0", false, format!("{name} digest {got} != pin {pin}"));
            return false;
        }
    }
    let loop_path = cfg.format_golden.join("loop-hold.clip.json");
    let closed = (|| -> Result<bool, String> {
        let text = std::fs::read_to_string(&loop_path)
            .map_err(|e| format!("cannot read loop-hold: {e}"))?;
        let clip = Clip::from_text(&text).map_err(|r| r.message)?;
        let closure = clip
            .loop_closure()
            .ok_or_else(|| "loop-hold has no loop range".to_string())?;
        Ok(closure.iter().all(|(_, worst)| *worst == 0.0))
    })();
    match closed {
        Ok(true) => {}
        Ok(false) => {
            report.record("G0", false, "loop-hold does not close exactly".into());
            return false;
        }
        Err(e) => {
            report.record("G0", false, e);
            return false;
        }
    }
    report.record(
        "G0",
        true,
        "runtime digests match the pinned Rust digests \
         (loop-hold, fac, shader); loop-hold closes exactly"
            .into(),
    );
    true
}

fn author_spec(cfg: &Cfg) -> Value {
    let work = cfg.workdir.to_string_lossy().to_string();
    serde_json::json!({
        "glb": cfg.lana.to_string_lossy(),
        "fps": 24,
        "fps_base": 1.0,
        "frame_range": [0, 48],
        "root": "mixamorig:Hips",
        "rot_plan": [
            {"bone": "mixamorig:LeftForeArm", "mode": "cubic",
             "keys": [[0, "X", 0], [12, "X", 100], [24, "X", 60],
                      [36, "X", 110], [48, "X", 0]]},
            {"bone": "mixamorig:LeftArm", "mode": "cubic",
             "keys": [[0, "X", 0], [12, "X", 25], [24, "X", 10],
                      [36, "X", -20], [48, "X", 0]]},
            {"bone": "mixamorig:LeftUpLeg", "mode": "linear",
             "keys": [[0, "X", 0], [12, "X", -40], [24, "X", -15],
                      [48, "X", 0]]},
            {"bone": "mixamorig:LeftLeg", "mode": "linear",
             "keys": [[0, "X", 0], [12, "X", 60], [24, "X", 20],
                      [48, "X", 0]]},
            {"bone": "mixamorig:Spine", "mode": "cubic",
             "keys": [[0, "X", 0], [24, "X", 15], [30, "X", 15],
                      [48, "X", 0]]},
            {"bone": "mixamorig:Head", "mode": "cubic",
             "keys": [[0, "X", 0], [12, "X", -10], [24, "X", -15],
                      [30, "X", -15], [36, "Y", 20], [48, "X", 0]]},
            {"bone": "mixamorig:RightArm", "mode": "linear",
             "keys": [[0, "X", 0], [24, "X", -50], [36, "X", -50],
                      [48, "X", 0]]},
            {"bone": "mixamorig:Hips", "mode": "linear",
             "keys": [[0, "Y", 0], [24, "Y", 8], [48, "Y", 0]]}
        ],
        "hips_loc_plan": [[0, [0.0, 0.0, 0.0]],
                          [24, [0.03, 0.01, -0.02]],
                          [48, [0.0, 0.0, 0.0]]],
        "morph_plan": [
            {"name": "Fac_Eye_Close", "mode": "linear",
             "keys": [[0, 0.0], [34, 0.0], [35, 1.0], [36, 0.0],
                      [48, 0.0]], "overrides": {}},
            {"name": "Fac_Mth_Smile", "mode": "cubic",
             "keys": [[0, 0.0], [24, 0.8], [48, 0.0]],
             "overrides": {}},
            {"name": "Fac_Mth_Open", "mode": "linear",
             "keys": [[0, 0.0], [24, 0.3], [36, 0.6], [48, 0.0]],
             "overrides": {"24": "CONSTANT"}}
        ],
        "moving_hold_bones": ["Spine", "Head"],
        "moving_hold_frame": 30,
        "sample_frames": [0, 48],
        "samples_out": format!("{work}/poses_before.json"),
        "save_blend": format!("{work}/scene_a.blend"),
    })
}

const ROT_BONES: [&str; 8] = [
    "mixamorig:LeftForeArm",
    "mixamorig:LeftArm",
    "mixamorig:LeftUpLeg",
    "mixamorig:LeftLeg",
    "mixamorig:Spine",
    "mixamorig:Head",
    "mixamorig:RightArm",
    "mixamorig:Hips",
];
const MORPHS: [&str; 3] = ["Fac_Eye_Close", "Fac_Mth_Smile", "Fac_Mth_Open"];

fn finish(cfg: &Cfg, report: &Report, ok: bool) -> Result<(), String> {
    let doc = serde_json::json!({
        "gates": report.gates,
        "measurements": report.measurements,
    });
    let path = cfg.workdir.join("gate_report.json");
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("cannot write gate report: {e}"))?;
    println!("H2 GATE {}", if ok { "PASS" } else { "FAIL" });
    if ok {
        Ok(())
    } else {
        Err("H2 gate failed; see gate_report.json".to_string())
    }
}

/// Strip the PNG text/time chunks (the twin criterion from
/// `h2_render.py`: byte-identical after stripping
/// tEXt/zTXt/iTXt/tIME).
fn strip_png(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    out.extend_from_slice(&data[..8.min(data.len())]);
    let mut pos = 8;
    while pos + 8 <= data.len() {
        let len =
            u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        let kind = &data[pos + 4..pos + 8];
        let total = 8 + len + 4;
        if pos + total > data.len() {
            break;
        }
        if !matches!(kind, b"tEXt" | b"zTXt" | b"iTXt" | b"tIME") {
            out.extend_from_slice(&data[pos..pos + total]);
        }
        pos += total;
        if kind == b"IEND" {
            break;
        }
    }
    out
}

pub fn gate_h2(args: &[String]) -> Result<(), String> {
    let cfg = parse_cfg(args)?;
    std::fs::create_dir_all(&cfg.workdir).map_err(|e| format!("cannot create workdir: {e}"))?;
    let mut report = Report {
        gates: BTreeMap::new(),
        measurements: Map::new(),
    };
    if !gate_g0(&cfg, &mut report) {
        return finish(&cfg, &report, false);
    }

    // G1: the extension registers.
    let g1 = run_bridge(
        &cfg,
        "register_check",
        &serde_json::json!({"bench_dir": cfg.bench_dir.to_string_lossy()}),
        "g1",
    );
    let g1_ok = matches!(
        &g1,
        Ok(v) if v["panel"].as_bool() == Some(true)
            && v["action_to_clip"].as_bool() == Some(true)
            && v["nla_refresh"].as_bool() == Some(true)
    );
    report.record(
        "G1",
        g1_ok,
        "Torogao bench panel + converter/NLA operators registered".into(),
    );
    if !g1_ok {
        return finish(&cfg, &report, false);
    }

    let binding =
        glb::RigBinding::from_glb(&glb::load_glb(&cfg.lana).map_err(|r| r.0)?).map_err(|r| r.0)?;
    let hier_bytes =
        std::fs::read(&cfg.hierarchy).map_err(|e| format!("cannot read hierarchy: {e}"))?;
    let rig = format!("{:x}", Sha256::digest(&hier_bytes));
    report.measure("rig_identity", Value::String(rig.clone()));
    report.measure("root_joint", Value::String(binding.root_joint.clone()));

    // Author the battery (bridge), settle natively.
    let scene_a_value = run_bridge(&cfg, "author", &author_spec(&cfg), "author")?;
    let mut scene_a: SceneDoc =
        serde_json::from_value(scene_a_value).map_err(|e| format!("bad authored scene: {e}"))?;
    let mut moved = 0usize;
    let targets: Vec<String> = [
        scene_a
            .animation
            .as_ref()
            .and_then(|a| a.active_action.clone()),
        scene_a.body.as_ref().and_then(|b| b.key_action.clone()),
    ]
    .into_iter()
    .flatten()
    .collect();
    for action in &mut scene_a.actions {
        if targets.contains(&action.name) {
            moved += convert::settle_handles_thirds(action);
        }
    }
    report.measure("handles_moved_to_thirds", Value::from(moved as u64));
    let poses_before = read_samples(&cfg.workdir.join("poses_before.json"))?;

    // G2: action -> clip -> freeze.
    let (doc_working, _notes) = convert::action_to_clip(
        &scene_a,
        &binding,
        CLIP_NAME,
        &rig,
        SESSION,
        Some((0, 48)),
        "agent",
    )
    .map_err(|r| r.0)?;
    let working = cfg.workdir.join("h2_battery_wave.clip.json");
    let frozen_a_path = cfg.workdir.join("h2_battery_wave.frozen.json");
    doc::write_document(&doc_working, &working).map_err(|r| r.0)?;
    let doc_a = match freeze(&cfg, &working, &frozen_a_path) {
        Ok(doc) => doc,
        Err(e) => {
            report.record("G2", false, format!("freeze failed: {e}"));
            return finish(&cfg, &report, false);
        }
    };
    let hips0 = doc_a["channels"]
        .as_array()
        .and_then(|channels| {
            channels.iter().find(|c| {
                c["target"]["kind"] == "joint"
                    && c["target"]["name"] == binding.root_joint
                    && c["target"]["property"] == "translation"
            })
        })
        .and_then(|c| c["keys"][0]["value"].as_array())
        .map(|v| {
            [
                v[0].as_f64().unwrap_or(0.0),
                v[1].as_f64().unwrap_or(0.0),
                v[2].as_f64().unwrap_or(0.0),
            ]
        });
    let rest = binding
        .rest_translation
        .get(&binding.root_joint)
        .cloned()
        .unwrap_or([0.0; 3]);
    let g2_ok = doc_a["rig"].as_str() == Some(rig.as_str())
        && hips0.is_some_and(|h| h.iter().zip(&rest).all(|(a, b)| (a - b).abs() < 1e-9));
    report.record(
        "G2",
        g2_ok,
        format!(
            "freeze ok; rig {}; frame-0 root translation {:?} vs GLB rest {:?}",
            doc_a["rig"].as_str().unwrap_or("?"),
            hips0,
            rest
        ),
    );
    report.measure(
        "clip_channels",
        Value::from(doc_a["channels"].as_array().map_or(0, Vec::len) as u64),
    );
    if !g2_ok {
        return finish(&cfg, &report, false);
    }
    let frozen_text = std::fs::read_to_string(&frozen_a_path)
        .map_err(|e| format!("cannot re-read frozen doc: {e}"))?;
    let clip_a = Clip::from_text(&frozen_text).map_err(|r| r.message)?;
    if let Some(closure) = clip_a.loop_closure() {
        let worst = closure.iter().map(|(_, w)| *w).fold(0.0_f64, f64::max);
        report.measure("loop_closure_max", serde_json::json!(worst));
    }
    report.measure("clip_digest_0_49", Value::String(clip_a.digest(0, 49)));

    // G3: clip -> action; evaluated poses at every frame.
    let build_a = convert::clip_to_action(&doc_a, &scene_a, &binding, None).map_err(|r| r.0)?;
    let build_a_path = cfg.workdir.join("build_a.json");
    std::fs::write(
        &build_a_path,
        serde_json::to_string(&build_a).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("cannot write build doc: {e}"))?;
    let work = cfg.workdir.to_string_lossy().to_string();
    run_bridge(
        &cfg,
        "import",
        &serde_json::json!({
            "blend": format!("{work}/scene_a.blend"),
            "build": build_a_path.to_string_lossy(),
            "export_out": format!("{work}/scene_b.json"),
            "sample_frames": [0, 48],
            "samples_out": format!("{work}/poses_after.json"),
            "save_blend": format!("{work}/scene_b.blend"),
        }),
        "import_a",
    )?;
    let scene_b = read_scene(&cfg.workdir.join("scene_b.json"))?;
    let poses_after = read_samples(&cfg.workdir.join("poses_after.json"))?;
    let mut worst_blender = 0.0_f64;
    let mut worst_clip = 0.0_f64;
    let hips_bone = scene_a
        .armature
        .as_ref()
        .and_then(|a| a.bones.iter().find(|b| b.name == binding.root_joint))
        .ok_or("scene has no root bone")?;
    for frame in 0..=48_i64 {
        let before = &poses_before.frames[frame as usize];
        let after = &poses_after.frames[frame as usize];
        let clip_values: BTreeMap<String, Vec<f64>> =
            clip_a.evaluate_all(frame).into_iter().collect();
        for bone_name in ROT_BONES {
            let bq = before
                .bones
                .iter()
                .find(|b| b.name == bone_name)
                .map(|b| b.prop_quat)
                .unwrap_or([0.0, 0.0, 0.0, 1.0]);
            let aq = after
                .bones
                .iter()
                .find(|b| b.name == bone_name)
                .map(|b| b.prop_quat)
                .unwrap_or([0.0, 0.0, 0.0, 1.0]);
            worst_blender =
                worst_blender.max(quat_max_diff(quat_normalized(bq), quat_normalized(aq)));
            let key = format!("joint:{bone_name}:rotation");
            if let Some(clip_q) = clip_values.get(&key) {
                if clip_q.len() == 4 {
                    worst_clip = worst_clip.max(quat_max_diff(
                        quat_normalized([clip_q[0], clip_q[1], clip_q[2], clip_q[3]]),
                        quat_normalized(aq),
                    ));
                }
            }
        }
        let loc_before = before
            .bones
            .iter()
            .find(|b| b.name == binding.root_joint)
            .map(|b| b.location)
            .unwrap_or([0.0; 3]);
        let loc_after = after
            .bones
            .iter()
            .find(|b| b.name == binding.root_joint)
            .map(|b| b.location)
            .unwrap_or([0.0; 3]);
        for i in 0..3 {
            worst_blender = worst_blender.max((loc_before[i] - loc_after[i]).abs());
        }
        let key = format!("joint:{}:translation", binding.root_joint);
        if let Some(clip_t) = clip_values.get(&key) {
            if clip_t.len() == 3 {
                let loc_clip = convert::hips_location_to_clip(&binding, hips_bone, loc_after);
                for i in 0..3 {
                    worst_clip = worst_clip.max((clip_t[i] - loc_clip[i]).abs());
                }
            }
        }
        let morph_before: BTreeMap<String, f64> = before.morphs.iter().cloned().collect();
        let morph_after: BTreeMap<String, f64> = after.morphs.iter().cloned().collect();
        for morph in MORPHS {
            let bv = morph_before.get(morph).copied().unwrap_or(0.0);
            let av = morph_after.get(morph).copied().unwrap_or(0.0);
            worst_blender = worst_blender.max((bv - av).abs());
            let key = format!("morph:{morph}:weight");
            if let Some(clip_w) = clip_values.get(&key) {
                if !clip_w.is_empty() {
                    worst_clip = worst_clip.max((clip_w[0] - av).abs());
                }
            }
        }
    }
    report.measure(
        "roundtrip_max_delta_blender",
        serde_json::json!(worst_blender),
    );
    report.measure(
        "roundtrip_max_delta_clip_eval",
        serde_json::json!(worst_clip),
    );
    let g3_ok = worst_blender <= BAND && worst_clip <= BAND;
    report.record(
        "G3",
        g3_ok,
        format!(
            "evaluated poses at every frame: original vs \
             round-tripped max {worst_blender:.3e}; frozen clip \
             evaluation vs round-tripped max {worst_clip:.3e}; \
             band {BAND:.0e}"
        ),
    );
    if !g3_ok {
        return finish(&cfg, &report, false);
    }

    // G4: action -> clip again; frozen bytes identical.
    let (doc_b, _notes_b) = convert::action_to_clip(
        &scene_b,
        &binding,
        CLIP_NAME,
        &rig,
        SESSION,
        Some((0, 48)),
        "converter",
    )
    .map_err(|r| r.0)?;
    let mut doc_b = doc_b;
    if let Some(obj) = doc_b.as_object_mut() {
        obj.remove("freeze");
    }
    let working_b = cfg.workdir.join("h2_roundtrip.clip.json");
    let frozen_b_path = cfg.workdir.join("h2_roundtrip.frozen.json");
    doc::write_document(&doc_b, &working_b).map_err(|r| r.0)?;
    let g4_freeze = freeze(&cfg, &working_b, &frozen_b_path);
    let g4_ok = match &g4_freeze {
        Ok(_) => std::fs::read(&frozen_a_path).ok() == std::fs::read(&frozen_b_path).ok(),
        Err(_) => false,
    };
    report.record(
        "G4",
        g4_ok,
        if g4_ok {
            "clip -> action -> clip frozen bytes identical".to_string()
        } else {
            "frozen bytes differ".to_string()
        },
    );
    if !g4_ok {
        return finish(&cfg, &report, false);
    }

    // G5: NLA front + evaluated flatten.
    let active_name = scene_b
        .animation
        .as_ref()
        .and_then(|a| a.active_action.clone())
        .unwrap_or_else(|| CLIP_NAME.to_string());
    let nla_result = run_bridge(
        &cfg,
        "nla_ops",
        &serde_json::json!({
            "bench_dir": cfg.bench_dir.to_string_lossy(),
            "blend": format!("{work}/scene_b.blend"),
            "ops": [
                {"op": "new_action", "name": "H2 Nod"},
                {"op": "add_track", "name": "Base"},
                {"op": "add_strip", "track": 0, "name": "Base",
                 "start": 0, "action": active_name, "influence": 1.0},
                {"op": "add_track", "name": "Overlay"},
                {"op": "add_strip", "track": 1, "name": "Overlay",
                 "start": 0, "action": "H2 Nod",
                 "blend_type": "ADD", "influence": 0.5},
                {"op": "refresh"},
                {"op": "set_item_mute", "index": 1, "value": true,
                 "track": 1, "strip": 0},
                {"op": "set_item_mute", "index": 1, "value": false,
                 "track": 1, "strip": 0},
                {"op": "set_active_index", "index": 1},
                {"op": "track_up"},
                {"op": "select"}
            ],
            "export_out": format!("{work}/scene_c.json"),
            "sample_frames": [0, 48],
            "samples_out": format!("{work}/samples_c.json"),
            "save_blend": format!("{work}/scene_c.blend"),
        }),
        "nla",
    )?;
    let ops = nla_result["ops"].as_array().cloned().unwrap_or_default();
    let items = ops
        .iter()
        .find(|o| o["op"] == "refresh")
        .and_then(|o| o["items"].as_u64())
        .unwrap_or(0);
    let mute_written = ops
        .iter()
        .find(|o| o["op"] == "set_item_mute")
        .and_then(|o| o["strip_mute"].as_bool())
        .unwrap_or(false);
    let order: Vec<String> = ops
        .iter()
        .find(|o| o["op"] == "track_up")
        .and_then(|o| o["order"].as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let scene_c = read_scene(&cfg.workdir.join("scene_c.json"))?;
    let samples_c = read_samples(&cfg.workdir.join("samples_c.json"))?;
    let flat = convert::flatten_from_samples(
        &scene_c,
        &samples_c,
        &binding,
        "lana/bench/h2_flatten",
        &rig,
        SESSION,
        Some((0, 48)),
        "converter",
    )
    .map_err(|r| r.0)?;
    let flat_path = cfg.workdir.join("h2_flatten.clip.json");
    doc::write_document(&flat, &flat_path).map_err(|r| r.0)?;
    let (ok_v, msg_v) = validate(&cfg, &flat_path);
    let strip_lines = flat["op_log"]
        .as_array()
        .map(|log| {
            log.iter()
                .filter(|e| e["op"].as_str().is_some_and(|s| s.starts_with("nla ")))
                .count()
        })
        .unwrap_or(0);
    let head_flat = flat["channels"]
        .as_array()
        .and_then(|channels| {
            channels.iter().find(|c| {
                c["target"]["name"] == "mixamorig:Head" && c["target"]["property"] == "rotation"
            })
        })
        .and_then(|c| {
            c["keys"].as_array().and_then(|keys| {
                keys.iter()
                    .find(|k| k["frame"].as_i64() == Some(10))
                    .and_then(|k| k["value"].as_array())
                    .map(|v| {
                        [
                            v[0].as_f64().unwrap_or(0.0),
                            v[1].as_f64().unwrap_or(0.0),
                            v[2].as_f64().unwrap_or(0.0),
                            v[3].as_f64().unwrap_or(1.0),
                        ]
                    })
            })
        });
    let head_before = samples_c.frames[10]
        .bones
        .iter()
        .find(|b| b.name == "mixamorig:Head")
        .map(|b| b.prop_quat)
        .unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let head_diff = head_flat.map_or(f64::INFINITY, |hf| {
        quat_max_diff(quat_normalized(head_before), quat_normalized(hf))
    });
    // The native NLA evaluator's flatten must agree with the
    // sampled one (the step-3 parity, inside the gate).
    let flat_nla = nla::flatten_from_nla(
        &scene_c,
        &binding,
        "lana/bench/h2_flatten",
        &rig,
        SESSION,
        0,
        48,
        Some((0, 48)),
        "converter",
    )
    .map_err(|r| r.0)?;
    let mut route_delta = 0.0_f64;
    if let (Some(a), Some(b)) = (flat["channels"].as_array(), flat_nla["channels"].as_array()) {
        for ca in a {
            if let Some(cb) = b.iter().find(|c| c["target"] == ca["target"]) {
                if let (Some(ka), Some(kb)) = (ca["keys"].as_array(), cb["keys"].as_array()) {
                    for (x, y) in ka.iter().zip(kb.iter()) {
                        if let (Some(vx), Some(vy)) = (x["value"].as_array(), y["value"].as_array())
                        {
                            for (u, v) in vx.iter().zip(vy.iter()) {
                                if let (Some(u), Some(v)) = (u.as_f64(), v.as_f64()) {
                                    route_delta = route_delta.max((u - v).abs());
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    report.measure("nla_route_max_delta", serde_json::json!(route_delta));
    let g5_ok = items == 2
        && mute_written
        && order == ["Overlay", "Base"]
        && ok_v
        && strip_lines == 2
        && head_diff <= BAND
        && route_delta <= BAND;
    report.record(
        "G5",
        g5_ok,
        format!(
            "front lists {items} strips, mute writes through, \
             track reorder {order:?}; flatten validates ({msg_v}), \
             strip provenance lines {strip_lines}, frame-10 head \
             delta {head_diff:.3e}, native NLA route delta \
             {route_delta:.3e}"
        ),
    );
    if !g5_ok {
        return finish(&cfg, &report, false);
    }

    // G6: pose asset round trip.
    let mut pose_doc = doc::new_document("lana/bench/h2_pose_wave24", &rig, (24, 1), 24, 24, None);
    doc::append_op(
        &mut pose_doc,
        "agent",
        SESSION,
        "pose record extracted from the battery clip's frame 24",
    );
    if let Some(channels) = doc_a["channels"].as_array() {
        for channel in channels {
            let key = channel["keys"]
                .as_array()
                .and_then(|keys| keys.iter().find(|k| k["frame"].as_i64() == Some(24)));
            let Some(key) = key else { continue };
            let mut single = serde_json::json!({
                "frame": 24,
                "value": key["value"],
                "interp": "step",
            });
            if let Some(kt) = key.get("key_type") {
                single["key_type"] = kt.clone();
            }
            doc::add_channel(
                &mut pose_doc,
                channel["target"]["kind"].as_str().unwrap_or(""),
                channel["target"]["name"].as_str().unwrap_or(""),
                channel["target"]["property"].as_str().unwrap_or(""),
                vec![single],
            )
            .map_err(|r| r.0)?;
        }
    }
    let pose_path = cfg.workdir.join("h2_pose.clip.json");
    doc::write_document(&pose_doc, &pose_path).map_err(|r| r.0)?;
    let (ok_pv, msg_pv) = validate(&cfg, &pose_path);
    let build_pose = convert::clip_to_pose_asset(&pose_doc, &scene_b, &binding).map_err(|r| r.0)?;
    let build_pose_path = cfg.workdir.join("build_pose.json");
    std::fs::write(
        &build_pose_path,
        serde_json::to_string(&build_pose).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("cannot write pose build: {e}"))?;
    let import_pose = run_bridge(
        &cfg,
        "import",
        &serde_json::json!({
            "blend": format!("{work}/scene_b.blend"),
            "build": build_pose_path.to_string_lossy(),
            "export_out": format!("{work}/scene_d.json"),
        }),
        "import_pose",
    )?;
    let is_asset = import_pose["actions"]["lana/bench/h2_pose_wave24"]["is_asset"]
        .as_bool()
        .unwrap_or(false);
    let scene_d = read_scene(&cfg.workdir.join("scene_d.json"))?;
    let (back, _n) = convert::action_to_clip(
        &scene_d,
        &binding,
        "lana/bench/h2_pose_wave24",
        &rig,
        SESSION,
        None,
        "converter",
    )
    .map_err(|r| r.0)?;
    let same = doc::document_equal(&back, &pose_doc);
    let g6_ok = ok_pv && is_asset && same;
    report.record(
        "G6",
        g6_ok,
        format!(
            "one-frame clip validates ({msg_pv}), imports as a \
             marked pose asset ({is_asset}), re-exports \
             identical ({same})"
        ),
    );
    if !g6_ok {
        return finish(&cfg, &report, false);
    }

    // G7: GLB export + census.
    let build_g7 = convert::clip_to_action(&doc_a, &scene_b, &binding, None).map_err(|r| r.0)?;
    let build_g7_path = cfg.workdir.join("build_g7.json");
    std::fs::write(
        &build_g7_path,
        serde_json::to_string(&build_g7).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("cannot write g7 build: {e}"))?;
    let witness_glb = cfg.workdir.join("h2_witness.glb");
    run_bridge(
        &cfg,
        "export_glb",
        &serde_json::json!({
            "blend": format!("{work}/scene_b.blend"),
            "build": build_g7_path.to_string_lossy(),
            "out": witness_glb.to_string_lossy(),
        }),
        "g7",
    )?;
    let census_of = |path: &Path| -> Result<Value, String> {
        let loaded = glb::load_glb(path).map_err(|r| r.0)?;
        glb::census_glb(&loaded, &path.to_string_lossy()).map_err(|r| r.0)
    };
    let result_census = census_of(&witness_glb)?;
    let src_census = census_of(&cfg.lana)?;
    let joints_ok = result_census["joints"] == src_census["joints"];
    let morphs_ok = result_census["morph_targets"] == src_census["morph_targets"];
    let anim = result_census["animations"]
        .as_array()
        .and_then(|a| a.first())
        .cloned();
    let (keys_max, dur) = match &anim {
        Some(anim) => {
            let samplers = anim["samplers"].as_array().cloned().unwrap_or_default();
            let keys_max = samplers
                .iter()
                .filter_map(|s| s["keys"].as_u64())
                .max()
                .unwrap_or(0);
            let dur = samplers
                .iter()
                .filter_map(|s| s["t_max"].as_f64())
                .fold(0.0_f64, f64::max);
            (keys_max, dur)
        }
        None => (0, 0.0),
    };
    let clip_ok = anim.is_some() && keys_max == 49 && (dur - 2.0).abs() < 0.021;
    report.measure("census", result_census.clone());
    let g7_ok = joints_ok && morphs_ok && clip_ok;
    report.record(
        "G7",
        g7_ok,
        format!(
            "census: joints {} ({joints_ok}), morphs {} ({morphs_ok}), \
             animation {:?} samplers max {keys_max} keys, duration \
             {dur:.3} s (authored 49 keys / 2.000 s)",
            result_census["joints"].as_array().map_or(0, Vec::len),
            result_census["morph_targets"]
                .as_array()
                .map_or(0, Vec::len),
            anim.as_ref().and_then(|a| a["name"].as_str()),
        ),
    );
    if !g7_ok {
        return finish(&cfg, &report, false);
    }

    // TWIN: the twin-render spot check (the retired
    // h2_render.py's criterion).
    let render_dir = cfg.workdir.join("render");
    std::fs::create_dir_all(&render_dir).map_err(|e| format!("cannot create render dir: {e}"))?;
    let twin = run_bridge(
        &cfg,
        "render_spot",
        &serde_json::json!({
            "glb": witness_glb.to_string_lossy(),
            "out_dir": render_dir.to_string_lossy(),
            "frame": 24,
        }),
        "twin",
    )?;
    let paths = twin["paths"].as_array().cloned().unwrap_or_default();
    let twin_ok = if paths.len() == 2 {
        let a = std::fs::read(paths[0].as_str().unwrap_or("")).unwrap_or_default();
        let b = std::fs::read(paths[1].as_str().unwrap_or("")).unwrap_or_default();
        !a.is_empty() && strip_png(&a) == strip_png(&b)
    } else {
        false
    };
    report.measure("twin_stripped_equal", Value::Bool(twin_ok));
    report.record(
        "TWIN",
        twin_ok,
        "twin render byte-identical after stripping PNG \
         text/time chunks"
            .into(),
    );
    finish(&cfg, &report, twin_ok)
}
