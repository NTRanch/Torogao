//! torogao-mocap — the manifested engine route for video-reference
//! motion capture (keeper item 8).
//!
//! Subcommands:
//!   from-stage --stage S.json --name N --out DIR [--config C]
//!              [--video-name V --video-sha256 H]
//!       Frozen landmark stage -> cleanup -> retarget -> emit.
//!       Writes <name>.clip.json (draft) and <name>.loss.json.
//!       The stage document is the frozen output of the estimation
//!       stage: {"meta": {"width": W, "height": H, "estimator": str,
//!       "model_sha256": str, ...}, "world": (N,33,3) with null for
//!       missing, "visibility": (N,33), "image": (N,33,2) with null
//!       for missing, "hands": {"Left": (N,21,3)|null, ...},
//!       "face": {"names": [...], "values": (N,K)} | null}
//!   freeze --clip C.json --check-bin BIN
//!       Validate + freeze a draft through the motion-clip bench,
//!       exactly as the Python CLI did (exit 3 names a bench
//!       regression via TG-CLIP-FREEZE-MISMATCH).
//!   laplace --stage S.json --name N --expect-period S [--expect-lag-ms M]
//!              [--config C]
//!       Laplace reference check over the stage's cleaned landmarks.
//!   build-rig --glb G.glb --out rig.json
//!       Rebuild a canonical rig document from a GLB's inverse bind
//!       matrices.
//!   estimate --video V --name N --out DIR [--config C]
//!              [--mediapipe-lib P]
//!       Video -> frozen landmark stage (the estimation stage,
//!       converted from mocap/estimate.py in row 165): writes
//!       <name>.stage.npz, <name>.stage.npz.meta.json and
//!       <name>.stage.json (the stage document from-stage consumes).
//!       Drives MediaPipe's own task runtime (libmediapipe.so,
//!       provisioned by tools/mocap/fetch_lib.sh) over the pinned
//!       .task models.
//!
//! Video is reference-only: estimate is the one subcommand that
//! reads a video, and its output enters the engine only as the
//! frozen stage document.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use torogao_mocap::cleanup::{CleanupConfig, cleanup};
use torogao_mocap::emit;
use torogao_mocap::laplace;
use torogao_mocap::retarget::Retargeter;
use torogao_mocap::rig::Rig;
use torogao_mocap::{LANDMARKS, MAX_FRAMES, V3};

fn sha256_file(path: &Path) -> Result<String, String> {
    let data = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let mut h = Sha256::new();
    h.update(&data);
    Ok(format!("{:x}", h.finalize()))
}

fn sha256_bytes(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    format!("{:x}", h.finalize())
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("parse {}: {e}", path.display()))
}

/// Config with the Python CLI's path resolution: relative model/rig
/// paths resolve against the config file's parent directory's parent
/// (the tools/mocap root in the Python layout; here simply honoured).
fn load_config(path: &Path) -> Result<Value, String> {
    let mut cfg = read_json(path)?;
    let base = path
        .canonicalize()
        .map_err(|e| format!("config path: {e}"))?
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_default();
    for k in ["pose_model", "face_model", "hand_model", "rig_file"] {
        if let Some(Value::String(s)) = cfg.get(k) {
            let p = Path::new(s);
            if !p.is_absolute() {
                let joined = base.join("..").join(p);
                if let Some(obj) = cfg.as_object_mut() {
                    obj.insert(k.to_string(), json!(joined.to_string_lossy()));
                }
            }
        }
    }
    Ok(cfg)
}

fn cfg_f64(cfg: &Value, key: &str) -> Result<f64, String> {
    cfg.get(key)
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("config missing numeric {key}"))
}

fn cfg_i64(cfg: &Value, key: &str) -> Result<i64, String> {
    cfg.get(key)
        .and_then(Value::as_i64)
        .ok_or_else(|| format!("config missing integer {key}"))
}

fn parse_v3_grid(v: &Value, what: &str) -> Result<Vec<Vec<V3>>, String> {
    let frames = v
        .as_array()
        .ok_or_else(|| format!("stage.{what} missing"))?;
    if frames.len() > MAX_FRAMES {
        return Err(format!("stage.{what} exceeds {MAX_FRAMES} frames"));
    }
    let mut out = Vec::with_capacity(frames.len());
    for f in frames {
        let lm = f
            .as_array()
            .filter(|a| a.len() == LANDMARKS)
            .ok_or_else(|| format!("stage.{what} frame must carry {LANDMARKS} landmarks"))?;
        let mut frame = Vec::with_capacity(LANDMARKS);
        for p in lm {
            match p {
                Value::Null => frame.push([f64::NAN, f64::NAN, f64::NAN]),
                Value::Array(a) if a.len() == 3 => {
                    let mut v3 = [0.0; 3];
                    for (i, cell) in v3.iter_mut().enumerate() {
                        *cell = a[i].as_f64().unwrap_or(f64::NAN);
                    }
                    frame.push(v3);
                }
                _ => return Err(format!("stage.{what} point must be null or [x,y,z]")),
            }
        }
        out.push(frame);
    }
    Ok(out)
}

fn parse_image_grid(v: &Value) -> Result<Vec<Vec<[f64; 2]>>, String> {
    let frames = v
        .as_array()
        .ok_or_else(|| "stage.image missing".to_string())?;
    if frames.len() > MAX_FRAMES {
        return Err(format!("stage.image exceeds {MAX_FRAMES} frames"));
    }
    let mut out = Vec::with_capacity(frames.len());
    for f in frames {
        let lm = f
            .as_array()
            .filter(|a| a.len() == LANDMARKS)
            .ok_or_else(|| "stage.image frame must carry 33 points".to_string())?;
        let mut frame = Vec::with_capacity(LANDMARKS);
        for p in lm {
            match p {
                Value::Null => frame.push([f64::NAN, f64::NAN]),
                Value::Array(a) if a.len() == 2 => {
                    frame.push([
                        a[0].as_f64().unwrap_or(f64::NAN),
                        a[1].as_f64().unwrap_or(f64::NAN),
                    ]);
                }
                _ => return Err("stage.image point must be null or [x,y]".to_string()),
            }
        }
        out.push(frame);
    }
    Ok(out)
}

fn parse_visibility(v: &Value, n: usize) -> Result<Vec<Vec<f64>>, String> {
    let frames = v
        .as_array()
        .ok_or_else(|| "stage.visibility missing".to_string())?;
    if frames.len() != n {
        return Err("stage.visibility frame count differs from world".to_string());
    }
    let mut out = Vec::with_capacity(n);
    for f in frames {
        let row = f
            .as_array()
            .filter(|a| a.len() == LANDMARKS)
            .ok_or_else(|| "stage.visibility frame must carry 33 values".to_string())?;
        out.push(row.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect());
    }
    Ok(out)
}

struct Stage {
    meta: Value,
    world: Vec<Vec<V3>>,
    visibility: Vec<Vec<f64>>,
    image: Vec<Vec<[f64; 2]>>,
    hands: BTreeMap<String, Vec<Vec<V3>>>,
    face: Option<(Vec<String>, Vec<Vec<f64>>)>,
}

fn parse_stage(doc: &Value) -> Result<Stage, String> {
    let world_raw = parse_v3_grid(doc.get("world").unwrap_or(&Value::Null), "world")?;
    let n = world_raw.len();
    // Frames with no detection arrive as NaN (null here): gate them
    // through the visibility channel before cleanup, as the Python did.
    let vis_raw = parse_visibility(doc.get("visibility").unwrap_or(&Value::Null), n)?;
    let mut visibility = vis_raw;
    let mut world = world_raw;
    for i in 0..n {
        for j in 0..LANDMARKS {
            if world[i][j][0].is_nan() {
                visibility[i][j] = 0.0;
            }
            for comp in world[i][j].iter_mut() {
                if comp.is_nan() {
                    *comp = 0.0;
                }
            }
        }
    }
    let image = parse_image_grid(doc.get("image").unwrap_or(&Value::Null))?;
    if image.len() != n {
        return Err("stage.image frame count differs from world".to_string());
    }
    let mut hands = BTreeMap::new();
    if let Some(h) = doc.get("hands").and_then(Value::as_object) {
        for side in ["Left", "Right"] {
            if let Some(arr) = h.get(side).filter(|v| !v.is_null()) {
                let frames = arr
                    .as_array()
                    .ok_or_else(|| "stage.hands frame list".to_string())?;
                let mut side_frames = Vec::with_capacity(frames.len());
                for f in frames {
                    let pts = f
                        .as_array()
                        .filter(|a| a.len() == 21)
                        .ok_or_else(|| "stage.hands frame must carry 21 landmarks".to_string())?;
                    let mut frame = Vec::with_capacity(21);
                    for p in pts {
                        match p {
                            Value::Null => frame.push([f64::NAN; 3]),
                            Value::Array(a) if a.len() == 3 => {
                                frame.push([
                                    a[0].as_f64().unwrap_or(f64::NAN),
                                    a[1].as_f64().unwrap_or(f64::NAN),
                                    a[2].as_f64().unwrap_or(f64::NAN),
                                ]);
                            }
                            _ => return Err("stage.hands point shape".to_string()),
                        }
                    }
                    side_frames.push(frame);
                }
                hands.insert(side.to_string(), side_frames);
            }
        }
    }
    let face = match doc.get("face") {
        Some(f) if !f.is_null() => {
            let names: Vec<String> = f["names"]
                .as_array()
                .ok_or_else(|| "stage.face.names missing".to_string())?
                .iter()
                .map(|v| v.as_str().unwrap_or("").to_string())
                .collect();
            let values: Vec<Vec<f64>> = f["values"]
                .as_array()
                .ok_or_else(|| "stage.face.values missing".to_string())?
                .iter()
                .map(|row| {
                    row.as_array()
                        .map(|a| a.iter().map(|x| x.as_f64().unwrap_or(f64::NAN)).collect())
                        .unwrap_or_default()
                })
                .collect();
            Some((names, values))
        }
        _ => None,
    };
    Ok(Stage {
        meta: doc.get("meta").cloned().unwrap_or_else(|| json!({})),
        world,
        visibility,
        image,
        hands,
        face,
    })
}

fn cleanup_cfg(cfg: &Value) -> Result<CleanupConfig, String> {
    Ok(CleanupConfig {
        confidence_tau: cfg_f64(cfg, "confidence_tau")?,
        spike_cap_mps: cfg_f64(cfg, "spike_cap_mps")?,
        max_gap: cfg_i64(cfg, "max_gap")?,
        savgol_window: cfg_i64(cfg, "savgol_window")? as usize,
        savgol_poly: cfg_i64(cfg, "savgol_poly")? as usize,
        foot_contact_eps_m: cfg_f64(cfg, "foot_contact_eps_m")?,
        foot_pin_min_frames: cfg_i64(cfg, "foot_pin_min_frames")? as usize,
        rate: cfg_i64(cfg, "rate_num")? as f64 / cfg_i64(cfg, "rate_den")? as f64,
    })
}

fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|w| w[0] == name)
        .map(|w| w[1].as_str())
}

fn need<'a>(args: &'a [String], name: &str) -> Result<&'a str, String> {
    arg(args, name).ok_or_else(|| format!("missing required {name}"))
}

fn default_config_path() -> PathBuf {
    // The route's config of record ships beside the crate's tool home.
    PathBuf::from("tools/mocap/config/default.json")
}

fn cmd_from_stage(args: &[String]) -> Result<i32, String> {
    let stage_path = Path::new(need(args, "--stage")?);
    let name = need(args, "--name")?.to_string();
    let out_dir = PathBuf::from(need(args, "--out")?);
    let cfg_path = arg(args, "--config")
        .map(PathBuf::from)
        .unwrap_or_else(default_config_path);
    let cfg = load_config(&cfg_path)?;
    let rig_path = cfg
        .get("rig_file")
        .and_then(Value::as_str)
        .ok_or_else(|| "config missing rig_file".to_string())?
        .to_string();
    let rig = Rig::from_json(&read_json(Path::new(&rig_path))?).map_err(|e| format!("rig: {e}"))?;
    let stage_doc = read_json(stage_path)?;
    let stage = parse_stage(&stage_doc)?;
    std::fs::create_dir_all(&out_dir).map_err(|e| format!("create out dir: {e}"))?;

    let ccfg = cleanup_cfg(&cfg)?;
    let (clean, creport) =
        cleanup(&stage.world, &stage.visibility, &ccfg).map_err(|e| format!("cleanup: {e}"))?;
    let solver = Retargeter::new(rig.clone());
    let solved = solver.solve(&clean);
    let rest_hips = rig.rest_pos["mixamorig:Hips"];
    let camera_rotation: [[f64; 3]; 3] = {
        let c = cfg
            .get("camera_rotation")
            .and_then(Value::as_array)
            .ok_or_else(|| "config missing camera_rotation".to_string())?;
        let mut m = [[0.0; 3]; 3];
        for r in 0..3 {
            for col in 0..3 {
                m[r][col] = c[r][col].as_f64().unwrap_or(0.0);
            }
        }
        m
    };
    let width = stage
        .meta
        .get("width")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let height = stage
        .meta
        .get("height")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let (trans, depth_diag) = emit::hips_translation_diag(
        &stage.image,
        width,
        height,
        cfg_f64(&cfg, "subject_height_m")?,
        cfg_i64(&cfg, "savgol_poly")? as usize,
        camera_rotation,
        rest_hips,
        Some(&clean),
    )
    .map_err(|e| format!("emit: {e}"))?;

    let mut losses: Vec<String> = vec![
        "Hips translation z from monocular torso-length perspective (scale depth anchored at the median nose-ankle span; torso pitch foreshortening divided out via the world track, whose z noise the depth inherits; constant-plane fallback if the torso segment is unmeasurable)".to_string(),
        "limb twist rides the two-bone bend-plane normal; axial twist is not independently observed".to_string(),
        "torso observed as one segment, distributed over Spine/Spine1/Spine2 by fixed weights 0.30/0.62/1.00".to_string(),
        "ToeBase, eyes, hair, cloth and twist joints are not driven by body capture (rest values)".to_string(),
        "keys are per-frame linear samples of the cleaned curves (sampling, named per DESIGN section 3.4)".to_string(),
    ];
    let mut hands_report = serde_json::Map::new();
    let mut finger_chans: Vec<Value> = Vec::new();
    if cfg.get("hands").and_then(Value::as_bool).unwrap_or(false) {
        let (chans, reports) = emit::finger_channels(&stage.hands, &rig);
        finger_chans = chans;
        for (side, r) in &reports {
            hands_report.insert(
                side.clone(),
                json!({"frames_detected": r.frames_detected, "frames_total": r.frames_total}),
            );
        }
        losses.push("finger channels carry flexion only; spread and twist are not observed; thumb opposition is approximate".to_string());
    }
    let face_arg = if cfg.get("face").and_then(Value::as_bool).unwrap_or(false) {
        stage
            .face
            .as_ref()
            .map(|(names, vals)| (names.as_slice(), vals.as_slice()))
    } else {
        None
    };
    let mut report_extra = serde_json::Map::new();
    if let Some((names, _)) = &face_arg {
        report_extra.insert(
            "face".to_string(),
            json!({"blendshapes": names.len(), "channels_emitted": emit::FACE_SUBSET.len()}),
        );
        losses.push(
            "face blendshapes ride as mocapface.* parameters awaiting binding to rig morph targets"
                .to_string(),
        );
    }
    let estimator = stage
        .meta
        .get("estimator")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    let model_sha = stage
        .meta
        .get("model_sha256")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let video_name = arg(args, "--video-name").unwrap_or("").to_string();
    let video_sha = arg(args, "--video-sha256").unwrap_or("").to_string();
    let ops = json!([
        {"seq": 0, "actor": "converter", "session": "mocap-pipeline/0.1.0",
         "op": format!("estimate {estimator} model sha256 {} from video sha256 {}", &model_sha[..model_sha.len().min(16)], &video_sha[..video_sha.len().min(16)])},
        {"seq": 1, "actor": "converter", "session": "mocap-pipeline/0.1.0",
         "op": "cleanup: confidence gate, spike reject, gap fill, Savitzky-Golay, foot pin (parameters in config)"},
        {"seq": 2, "actor": "converter", "session": "mocap-pipeline/0.1.0",
         "op": "retarget onto canonical162 by analytic frame construction; DRAFT - hand finishing required before production freeze"},
    ]);
    let doc = emit::build_clip(
        &name,
        &solved,
        &trans,
        face_arg,
        &finger_chans,
        &rig,
        cfg_i64(&cfg, "rate_num")?,
        cfg_i64(&cfg, "rate_den")?,
        &ops,
    );
    let clip_path = out_dir.join(format!("{name}.clip.json"));
    let clip_text = serde_json::to_string(&doc).map_err(|e| format!("serialise clip: {e}"))?;
    std::fs::write(&clip_path, &clip_text).map_err(|e| format!("write clip: {e}"))?;
    let clip_sha = sha256_bytes(clip_text.as_bytes());
    let channels = doc["channels"].as_array().map(|c| c.len()).unwrap_or(0);
    let mut report = json!({
        "video": video_name,
        "video_sha256": video_sha,
        "estimator": stage.meta,
        "cleanup": {
            "gated": creport.gated,
            "spikes": creport.spikes,
            "filled": creport.filled,
            "held_gaps": creport.held_gaps,
            "foot_pinned_frames": creport.foot_pinned_frames,
        },
        "hands": Value::Object(hands_report),
        "depth_track": depth_diag.to_json(),
        "losses": losses,
        "channels": channels,
        "frames": trans.len(),
        "driven_joints": torogao_mocap::retarget::driven().len(),
        "clip_sha256": clip_sha,
    });
    if let Some(obj) = report.as_object_mut() {
        for (k, v) in report_extra {
            obj.insert(k, v);
        }
    }
    let loss_path = out_dir.join(format!("{name}.loss.json"));
    let loss_text =
        serde_json::to_string_pretty(&report).map_err(|e| format!("serialise loss: {e}"))?;
    std::fs::write(&loss_path, loss_text).map_err(|e| format!("write loss: {e}"))?;
    println!(
        "draft clip: {} ({channels} channels, {} frames)",
        clip_path.display(),
        trans.len()
    );
    println!("clip sha256: {clip_sha}");
    Ok(0)
}

fn run_check(bin: &str, args: &[&str]) -> Result<(i32, String, String), String> {
    let out = std::process::Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| format!("run check-bin {bin}: {e}"))?;
    Ok((
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    ))
}

fn cmd_freeze(args: &[String]) -> Result<i32, String> {
    let clip = need(args, "--clip")?;
    let bin = need(args, "--check-bin")?;
    let (rc, stdout, stderr) = run_check(bin, &[clip])?;
    println!("{}", stdout.trim());
    if rc != 0 {
        eprintln!("{}", stderr.trim());
        return Ok(rc);
    }
    let frozen = clip.replace(".clip.json", ".frozen.clip.json");
    let (rc, stdout, stderr) = run_check(
        bin,
        &[
            "--freeze",
            "torogao-format motion_clip (mocap draft proof)",
            "tier2-1e-6",
            clip,
        ],
    )?;
    if rc != 0 {
        eprintln!("{}", stderr.trim());
        return Ok(rc);
    }
    std::fs::write(&frozen, &stdout).map_err(|e| format!("write frozen: {e}"))?;
    let (rc, stdout, stderr) = run_check(bin, &[&frozen])?;
    println!("{}", stdout.trim());
    if rc != 0 {
        if stdout.contains("TG-CLIP-FREEZE-MISMATCH") {
            eprintln!(
                "BENCH REGRESSION: frozen draft fails revalidation via TG-CLIP-FREEZE-MISMATCH — torogao-format canonical writer f64 instability (see tools/mocap/FINDING-torogao-format-f64.md; cured once, 2026-11-30 — this is a recurrence). The draft itself is valid."
            );
            return Ok(3);
        }
        eprintln!("{}", stderr.trim());
        return Ok(rc);
    }
    println!("frozen draft: {frozen}");
    Ok(0)
}

fn cmd_laplace(args: &[String]) -> Result<i32, String> {
    let stage_path = Path::new(need(args, "--stage")?);
    let name = need(args, "--name")?.to_string();
    let expect_p: f64 = need(args, "--expect-period")?
        .parse()
        .map_err(|_| "bad --expect-period".to_string())?;
    let expect_lag: Option<f64> = match arg(args, "--expect-lag-ms") {
        Some(s) => Some(s.parse().map_err(|_| "bad --expect-lag-ms".to_string())?),
        None => None,
    };
    let cfg_path = arg(args, "--config")
        .map(PathBuf::from)
        .unwrap_or_else(default_config_path);
    let cfg = load_config(&cfg_path)?;
    let stage = parse_stage(&read_json(stage_path)?)?;
    let ccfg = cleanup_cfg(&cfg)?;
    let (clean, _) =
        cleanup(&stage.world, &stage.visibility, &ccfg).map_err(|e| format!("cleanup: {e}"))?;
    let detected = stage
        .meta
        .get("detected_frames")
        .and_then(Value::as_u64)
        .unwrap_or(clean.len() as u64);
    println!(
        "{name}: frames {}, detected {detected}/{}",
        clean.len(),
        clean.len()
    );
    let core = laplace::motion_signal(&clean, &laplace::CORE);
    let lower = laplace::motion_signal(&clean, &laplace::LOWER);
    let (period, r) = laplace::autocorr_period(&core, 30.0, 0.25, 0.95);
    let ok_p = (period - expect_p).abs() / expect_p <= 0.15;
    println!(
        "{name}: core cycle {period:.3} s (autocorr r {r:.2}) vs study {expect_p:.3} s -> {} ({:+.1}%)",
        if ok_p { "AGREE" } else { "DISAGREE" },
        100.0 * (period - expect_p) / expect_p
    );
    let (lag, rl) = laplace::xcorr_lag(&core, &lower, 30.0, 0.5);
    let mut line = format!(
        "{name}: lower-band lag {:+.0} ms (xcorr r {rl:.2})",
        lag * 1000.0
    );
    if let Some(el) = expect_lag {
        line.push_str(&format!(
            " vs study {el:+.0} ms -> {}",
            if (lag * 1000.0 - el).abs() <= 80.0 {
                "AGREE"
            } else {
                "DISAGREE"
            }
        ));
    }
    println!("{line}");
    Ok(0)
}

fn cmd_build_rig(args: &[String]) -> Result<i32, String> {
    let glb_path = Path::new(need(args, "--glb")?);
    let out_path = Path::new(need(args, "--out")?);
    let data = std::fs::read(glb_path).map_err(|e| format!("read GLB: {e}"))?;
    let doc = torogao_mocap::build_rig::build_rig_document(&data, &glb_path.to_string_lossy())
        .map_err(|e| format!("build-rig: {e}"))?;
    let text = serde_json::to_string_pretty(&doc).map_err(|e| format!("serialise rig: {e}"))?;
    std::fs::write(out_path, text).map_err(|e| format!("write rig: {e}"))?;
    let joints = doc["hierarchy"].as_array().map(|h| h.len()).unwrap_or(0);
    let sha = doc["hierarchy_sha256"].as_str().unwrap_or("");
    println!(
        "wrote {}: {joints} joints, hierarchy sha {}...",
        out_path.display(),
        &sha[..sha.len().min(16)]
    );
    Ok(0)
}

fn cmd_estimate(args: &[String]) -> Result<i32, String> {
    let video = PathBuf::from(need(args, "--video")?);
    let name = need(args, "--name")?.to_string();
    let out_dir = PathBuf::from(need(args, "--out")?);
    let cfg_path = arg(args, "--config")
        .map(PathBuf::from)
        .unwrap_or_else(default_config_path);
    let cfg = load_config(&cfg_path)?;
    let get_s = |k: &str| -> Result<String, String> {
        cfg.get(k)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| format!("config missing string {k}"))
    };
    let get_os =
        |k: &str| -> Option<String> { cfg.get(k).and_then(Value::as_str).map(str::to_string) };
    let lib = match arg(args, "--mediapipe-lib") {
        Some(p) => PathBuf::from(p),
        None => match std::env::var_os("TOROGAO_MEDIAPIPE_LIB") {
            Some(v) => PathBuf::from(v),
            None => {
                // <tools/mocap>/lib/libmediapipe.so: the config lives
                // in <tools/mocap>/config/, so the lib sits beside it.
                let canon = cfg_path
                    .canonicalize()
                    .map_err(|e| format!("config path: {e}"))?;
                canon
                    .parent()
                    .and_then(Path::parent)
                    .map(|root| root.join("lib").join("libmediapipe.so"))
                    .ok_or_else(|| "cannot derive mediapipe lib path".to_string())?
            }
        },
    };
    let ecfg = torogao_mocap_estimate::EstimatorConfig {
        pose_model: PathBuf::from(get_s("pose_model")?),
        pose_model_sha256: get_os("pose_model_sha256"),
        face_model: PathBuf::from(get_s("face_model")?),
        face_model_sha256: get_os("face_model_sha256"),
        hand_model: PathBuf::from(get_s("hand_model")?),
        hand_model_sha256: get_os("hand_model_sha256"),
        rate_num: cfg_i64(&cfg, "rate_num")?,
        rate_den: cfg_i64(&cfg, "rate_den")?,
        min_detection_confidence: cfg_f64(&cfg, "min_detection_confidence")? as f32,
        min_presence_confidence: cfg_f64(&cfg, "min_presence_confidence")? as f32,
        hands: cfg.get("hands").and_then(Value::as_bool).unwrap_or(false),
        face: cfg.get("face").and_then(Value::as_bool).unwrap_or(false),
        mediapipe_lib: lib,
    };
    let data = torogao_mocap_estimate::estimate_video(&ecfg, &video)
        .map_err(|e| format!("estimate: {e}"))?;
    std::fs::create_dir_all(&out_dir).map_err(|e| format!("create out dir: {e}"))?;
    torogao_mocap_estimate::write_stage_files(&out_dir, &name, &data)
        .map_err(|e| format!("write stage: {e}"))?;
    // The frozen stage document from-stage consumes (the crate's
    // stage_json, value-verified against the Python capture).
    let stage_path = out_dir.join(format!("{name}.stage.json"));
    let doc = torogao_mocap_estimate::stage_json(&data);
    std::fs::write(
        &stage_path,
        serde_json::to_string(&doc).map_err(|e| format!("stage json: {e}"))?,
    )
    .map_err(|e| format!("write stage json: {e}"))?;
    println!(
        "stage: {} ({} frames from {} source frames)",
        out_dir.join(format!("{name}.stage.npz")).display(),
        data.frames(),
        data.src_frames
    );
    Ok(0)
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some((cmd, rest)) = argv.split_first() else {
        eprintln!("usage: torogao-mocap <from-stage|freeze|laplace|build-rig|estimate> [args]");
        return ExitCode::from(2);
    };
    let result = match cmd.as_str() {
        "from-stage" => cmd_from_stage(rest),
        "freeze" => cmd_freeze(rest),
        "laplace" => cmd_laplace(rest),
        "build-rig" => cmd_build_rig(rest),
        "estimate" => cmd_estimate(rest),
        other => Err(format!("unknown subcommand {other:?}")),
    };
    match result {
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Err(msg) => {
            let _ = writeln!(std::io::stderr(), "torogao-mocap: {msg}");
            ExitCode::from(1)
        }
    }
}

// The CLI reads the stage's own sha for provenance in tests.
#[allow(dead_code)]
fn _unused(p: &Path) -> Result<String, String> {
    sha256_file(p)
}
