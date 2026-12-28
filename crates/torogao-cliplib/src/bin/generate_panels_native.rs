//! Port of `tools/manga-panels/generate_panels_native.py` —
//! torogao-native panel generation (R-3).
//!
//! Drop-in native replacement for the manga pipeline's
//! generate_panels.py: same caller contract (page SPEC in, panel
//! PNGs + gen-log.json out), but panels execute through
//! torogao-gen (the torogao-gen-proof driver over SdxlModel)
//! instead of POSTing graphs to a ComfyUI instance.
//!
//! Mode mapping (SPEC gen block -> torogao-gen):
//!   txt2img            -> GenParams (sampler dpmpp_2m, scheduler karras)
//!   img2img            -> generate_img2img, strength = denoise
//!   use_ipadapter      -> generate_conditioned IpSpec on txt2img
//!   img2img+ipadapter  -> REFUSED by name: torogao-gen has no
//!                         combined init+IPAdapter path yet; a
//!                         named native gap, never a silent fallback.
//!
//! gen-log.json keeps the oracle's record shape per panel:
//! {prompt_id, queue_wait_s, gen_wall_s, bytes, panel, mode, seed}
//! with prompt_id carrying the native run id, plus additive fields
//! (engine, record).

use serde_json::{Map, Value, json};
use std::io::Write;
use std::time::Instant;
use torogao_cliplib::pyjson::{dumps_pretty, repr_f64};

fn expanduser(p: &str) -> String {
    if let Some(rest) = p.strip_prefix("~/") {
        let home = std::env::var("HOME").unwrap_or_default();
        format!("{home}/{rest}")
    } else {
        p.to_string()
    }
}

fn ckpt() -> String {
    expanduser("~/.HF/models/strobe-gen/WAI.safetensors")
}
fn tokenizers() -> String {
    expanduser("~/.local/share/torogao-factory/tokenizers")
}
fn ipadapter() -> String {
    expanduser("~/.HF/models/conditioning/ipadapter/ip-adapter-plus_sdxl_vit-h.safetensors")
}
fn clip_vision() -> String {
    expanduser("~/.HF/models/conditioning/clip_vision/CLIP-ViT-H-14-laion2B-s32B-b79K.safetensors")
}

/// Python `str()` of a JSON scalar from the SPEC (ints plain,
/// floats via repr, strings as-is).
fn py_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else {
                repr_f64(n.as_f64().unwrap())
            }
        }
        Value::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        Value::Null => "None".to_string(),
        other => other.to_string(),
    }
}

fn py_bool(v: &Value) -> &'static str {
    // Python truthiness for the SPEC values used here: missing /
    // null / false are falsy, anything else truthy.
    match v {
        Value::Null => "False",
        Value::Bool(b) => {
            if *b {
                "True"
            } else {
                "False"
            }
        }
        _ => "True",
    }
}

fn truthy(v: Option<&Value>) -> bool {
    matches!(v, Some(Value::Bool(true)))
        || matches!(v, Some(Value::Number(n)) if n.as_f64() != Some(0.0))
        || matches!(v, Some(Value::String(s)) if !s.is_empty())
}

struct PanelError(String);

fn run_panel(
    proof: &str,
    gspec: &Map<String, Value>,
    ref_path: Option<&str>,
    out_path: &str,
    record_path: &str,
) -> Result<Map<String, Value>, PanelError> {
    let panel_id = gspec["panel_id"].as_str().unwrap();
    let run_id = format!("manga-{panel_id}");
    let mut cmd: Vec<String> = vec![
        proof.to_string(),
        "--checkpoint".into(),
        ckpt(),
        "--tokenizers".into(),
        tokenizers(),
        "--out".into(),
        out_path.to_string(),
        "--record".into(),
        record_path.to_string(),
        "--run-id".into(),
        run_id.clone(),
        "--prompt".into(),
        py_str(&gspec["prompt"]),
        "--negative".into(),
        py_str(&gspec["negative"]),
        "--seed".into(),
        py_str(&gspec["seed"]),
        "--steps".into(),
        py_str(gspec.get("steps").unwrap_or(&json!(28))),
        "--cfg".into(),
        py_str(gspec.get("cfg").unwrap_or(&json!(6.0))),
        "--width".into(),
        py_str(&gspec["width"]),
        "--height".into(),
        py_str(&gspec["height"]),
        "--sampler".into(),
        "dpmpp_2m".into(),
        "--scheduler".into(),
        "karras".into(),
    ];
    if truthy(gspec.get("use_ipadapter")) && gspec["mode"].as_str() == Some("img2img") {
        return Err(PanelError(format!(
            "native_gap: img2img+ipadapter has no torogao-gen path yet (panel {panel_id}); \
             refusing rather than dropping the identity conditioning"
        )));
    }
    if gspec["mode"].as_str() == Some("img2img") {
        cmd.push("--init".into());
        cmd.push(ref_path.unwrap_or("").to_string());
        cmd.push("--strength".into());
        cmd.push(py_str(gspec.get("denoise").unwrap_or(&json!(0.5))));
    }
    if truthy(gspec.get("use_ipadapter")) {
        cmd.push("--ipadapter".into());
        cmd.push(ipadapter());
        cmd.push("--clip-vision".into());
        cmd.push(clip_vision());
        cmd.push("--reference".into());
        cmd.push(ref_path.unwrap_or("").to_string());
        cmd.push("--ip-scale".into());
        cmd.push(py_str(
            gspec.get("ipadapter_weight").unwrap_or(&json!(0.35)),
        ));
    }
    let t0 = Instant::now();
    let proc = std::process::Command::new(&cmd[0])
        .args(&cmd[1..])
        .output()
        .map_err(|e| PanelError(format!("failed to spawn {}: {e}", cmd[0])))?;
    let wall = (t0.elapsed().as_secs_f64() * 10.0).round_ties_even() / 10.0;
    if proc.status.code() != Some(0) {
        let stderr = String::from_utf8_lossy(&proc.stderr);
        let tail: String = stderr
            .chars()
            .rev()
            .take(800)
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        return Err(PanelError(format!(
            "torogao-gen failed for {panel_id}: {tail}"
        )));
    }
    let bytes = std::fs::metadata(out_path).unwrap().len();
    let mut rec = Map::new();
    rec.insert("prompt_id".into(), json!(run_id));
    rec.insert("queue_wait_s".into(), json!(0));
    rec.insert("gen_wall_s".into(), json!(wall));
    rec.insert("bytes".into(), json!(bytes));
    rec.insert("engine".into(), json!("torogao-gen"));
    rec.insert(
        "record".into(),
        json!(
            std::path::Path::new(record_path)
                .file_name()
                .unwrap()
                .to_string_lossy()
        ),
    );
    Ok(rec)
}

/// Python dict `repr` for the flat record dicts printed by the
/// original (`print(f"[{id}] done {rec}")`).
fn py_dict_repr(m: &Map<String, Value>) -> String {
    let parts: Vec<String> = m
        .iter()
        .map(|(k, v)| {
            let vs = match v {
                Value::String(s) => format!("'{s}'"),
                Value::Number(n) => {
                    if let Some(i) = n.as_i64() {
                        i.to_string()
                    } else if let Some(u) = n.as_u64() {
                        u.to_string()
                    } else {
                        repr_f64(n.as_f64().unwrap())
                    }
                }
                other => other.to_string(),
            };
            format!("'{k}': {vs}")
        })
        .collect();
    format!("{{{}}}", parts.join(", "))
}

fn main() {
    std::process::exit(run());
}

fn run() -> i32 {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut spec_path: Option<String> = None;
    let mut out_dir: Option<String> = None;
    let mut proof =
        std::env::var("TOROGAO_GEN_PROOF").unwrap_or_else(|_| "torogao-gen-proof".to_string());
    let mut only: Option<Vec<String>> = None;
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--out-dir" => {
                out_dir = Some(argv[i + 1].clone());
                i += 2;
            }
            "--proof" => {
                proof = argv[i + 1].clone();
                i += 2;
            }
            "--only" => {
                only = Some(argv[i + 1].split(',').map(|s| s.to_string()).collect());
                i += 2;
            }
            other => {
                spec_path = Some(other.to_string());
                i += 1;
            }
        }
    }
    let spec_path = spec_path.expect("usage: generate-panels-native <spec> --out-dir <dir>");
    let out_dir = out_dir.expect("--out-dir is required");
    let spec: Value = serde_json::from_str(&std::fs::read_to_string(&spec_path).unwrap()).unwrap();
    std::fs::create_dir_all(&out_dir).unwrap();
    let rec_dir = std::path::Path::new(&out_dir).join("records");
    std::fs::create_dir_all(&rec_dir).unwrap();
    // os.path.dirname(os.path.abspath(spec)) — no symlink resolution.
    let spec_abs = if std::path::Path::new(&spec_path).is_absolute() {
        std::path::PathBuf::from(&spec_path)
    } else {
        std::env::current_dir().unwrap().join(&spec_path)
    };
    let spec_dir = spec_abs.parent().unwrap().to_path_buf();
    let mut log: Vec<Value> = Vec::new();
    for row in spec["rows"].as_array().unwrap() {
        for panel in row["panels"].as_array().unwrap() {
            let Some(gen0) = panel.get("gen") else {
                continue;
            };
            let panel_id = panel["id"].as_str().unwrap();
            if let Some(only) = &only {
                if !only.iter().any(|o| o == panel_id) {
                    continue;
                }
            }
            let mut gspec = gen0.as_object().unwrap().clone();
            gspec.insert("panel_id".into(), json!(panel_id));
            let ref_path: Option<String> = match gspec.get("ref") {
                Some(Value::String(r)) if !r.is_empty() => {
                    if std::path::Path::new(r).is_absolute() {
                        Some(r.clone())
                    } else {
                        Some(spec_dir.join(r).to_string_lossy().to_string())
                    }
                }
                _ => None,
            };
            let out_name = std::path::Path::new(panel["art"]["file"].as_str().unwrap())
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string();
            let out_path = std::path::Path::new(&out_dir).join(&out_name);
            println!(
                "[{panel_id}] mode={} ipadapter={} -> {out_name}",
                gspec["mode"].as_str().unwrap(),
                py_bool(gspec.get("use_ipadapter").unwrap_or(&Value::Null)),
            );
            std::io::stdout().flush().unwrap();
            let record_path = rec_dir.join(format!("{panel_id}.json"));
            let mut rec = match run_panel(
                &proof,
                &gspec,
                ref_path.as_deref(),
                &out_path.to_string_lossy(),
                &record_path.to_string_lossy(),
            ) {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("RuntimeError: {}", e.0);
                    return 1;
                }
            };
            rec.insert("panel".into(), json!(panel_id));
            rec.insert("mode".into(), gspec["mode"].clone());
            rec.insert("seed".into(), gspec["seed"].clone());
            println!("[{panel_id}] done {}", py_dict_repr(&rec));
            log.push(Value::Object(rec));
        }
    }
    let log_path = std::path::Path::new(&out_dir).join("gen-log.json");
    std::fs::write(&log_path, dumps_pretty(&Value::Array(log.clone()), 2)).unwrap();
    println!("generated {} panels", log.len());
    0
}
