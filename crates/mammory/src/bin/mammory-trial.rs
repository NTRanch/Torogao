//! Trial driver for the sway model (the by-hand surface, in
//! the jiggle-trial pattern): runs a named thorax motion preset
//! through [`SwayModel`] and reports the mechanical evidence —
//! per-point displacement census, final-frame values at the
//! census points, subdivision mesh size, and a step-cost probe.
//! No eye verdict lives here; quality is the Owner's gate.
//!
//! Usage:
//!   mammory-trial [--preset run|bounce|dance] [--volume 400]
//!              [--condition bra] [--side L|R] [--cycles 4]
//!              [--softness 1.0] [--damping 1.0] [--subdiv 2]
//!   mammory-trial --lab   (scripted lab surface: one JSON
//!              command per line on stdin, one JSON result per
//!              line on stdout; see `lab()` below)
//!
//! Defaults are the demo's: preset run, 400 mL, bra, side L,
//! 4 cycles, softness 1, damping 1, subdivision level 2.

use std::f64::consts::PI;
use std::process::ExitCode;
use std::time::Instant;

use mammory::{
    BreastSide, Condition, POINTS, SwayModel, arm_swing, drive_from_poses, mesh_for_level,
};

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn parse<T: std::str::FromStr>(args: &[String], name: &str, default: T) -> Result<T, String> {
    match arg_value(args, name) {
        Some(v) => v.parse().map_err(|_| format!("bad value for {name}: {v}")),
        None => Ok(default),
    }
}

/// One preset's pose sequence: (positions, rotations, arm swings).
type PoseSeq = (Vec<[f64; 3]>, Vec<[[f64; 3]; 3]>, Vec<f64>);

/// The demo's motion presets (pose sequences; drives derived
/// with loop padding at 60 fps, as in the demo view).
fn preset(name: &str) -> Result<(Vec<[f64; 9]>, Vec<f64>), String> {
    let (positions, rotations, arms): PoseSeq = match name {
        "run" => {
            let n = 36;
            let mut p = Vec::new();
            let mut r = Vec::new();
            let mut a = Vec::new();
            for i in 0..n {
                let phase = 2.0 * PI * (i as f64) / (n as f64);
                p.push([
                    0.012 * phase.sin(),
                    0.044 * (2.0 * phase).sin(),
                    0.016 * phase.cos(),
                ]);
                let yaw = 0.11 * phase.sin();
                let pitch = 0.045 * (2.0 * phase).cos();
                let (cy, sy) = (yaw.cos(), yaw.sin());
                let (cp, sp) = (pitch.cos(), pitch.sin());
                r.push([
                    [cy, sy * sp, sy * cp],
                    [0.0, cp, -sp],
                    [-sy, cy * sp, cy * cp],
                ]);
                a.push(arm_swing(32.0 * phase.sin(), -32.0 * phase.sin()));
            }
            (p, r, a)
        }
        "bounce" => {
            let n = 30;
            let mut p = Vec::new();
            let mut r = Vec::new();
            let mut a = Vec::new();
            for i in 0..n {
                let phase = 2.0 * PI * (i as f64) / (n as f64);
                p.push([0.0, 0.052 * phase.sin(), 0.008 * phase.cos()]);
                let pitch = 0.03 * phase.cos();
                let (cp, sp) = (pitch.cos(), pitch.sin());
                r.push([[1.0, 0.0, 0.0], [0.0, cp, -sp], [0.0, sp, cp]]);
                a.push(0.0);
            }
            (p, r, a)
        }
        "dance" => {
            let n = 48;
            let mut p = Vec::new();
            let mut r = Vec::new();
            let mut a = Vec::new();
            for i in 0..n {
                let phase = 2.0 * PI * (i as f64) / (n as f64);
                p.push([
                    0.035 * phase.sin(),
                    0.022 * (2.0 * phase).sin(),
                    0.012 * (2.0 * phase).cos(),
                ]);
                let yaw = 0.18 * phase.sin();
                let roll = 0.07 * phase.cos();
                let (cy, sy) = (yaw.cos(), yaw.sin());
                let (cr, sr) = (roll.cos(), roll.sin());
                r.push([
                    [cy * cr, -cy * sr, sy],
                    [sr, cr, 0.0],
                    [-sy * cr, sy * sr, cy],
                ]);
                a.push(arm_swing(20.0 * phase.cos(), -15.0 * phase.sin()));
            }
            (p, r, a)
        }
        other => return Err(format!("unknown preset {other} (run|bounce|dance)")),
    };
    let drives = drive_from_poses(&positions, &rotations, 60.0, true).map_err(|e| e.to_string())?;
    Ok((drives, arms))
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--lab") {
        return lab();
    }
    let preset_name = arg_value(&args, "--preset").unwrap_or_else(|| "run".to_owned());
    let volume: f64 = parse(&args, "--volume", 400.0)?;
    let condition =
        Condition::parse(&arg_value(&args, "--condition").unwrap_or_else(|| "bra".to_owned()))
            .map_err(|e| e.to_string())?;
    let side = BreastSide::parse(&arg_value(&args, "--side").unwrap_or_else(|| "L".to_owned()))
        .map_err(|e| e.to_string())?;
    let cycles: usize = parse(&args, "--cycles", 4)?;
    let softness: f64 = parse(&args, "--softness", 1.0)?;
    let damping: f64 = parse(&args, "--damping", 1.0)?;
    let subdiv: u32 = parse(&args, "--subdiv", 2)?;

    let (drives, arms) = preset(&preset_name)?;
    let mut model = SwayModel::new(volume, condition, true, side, softness, damping)
        .map_err(|e| e.to_string())?;

    let mut max_per_point = [0.0f64; 19];
    let mut last = [[0.0; 3]; 19];
    let mut steps = 0usize;
    for _ in 0..cycles {
        for (d, a) in drives.iter().zip(arms.iter()) {
            let (disp, _) = model
                .step_coords(1.0 / 60.0, *d, *a)
                .map_err(|e| e.to_string())?;
            for (i, p) in disp.iter().enumerate() {
                let m = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
                if m > max_per_point[i] {
                    max_per_point[i] = m;
                }
            }
            last = disp;
            steps += 1;
        }
    }

    println!(
        "mammory-trial: preset={preset_name} volume={volume} condition={} side={} softness={softness} damping={damping}",
        condition.as_str(),
        side.as_str()
    );
    println!(
        "steps: {steps} ({} drive frames x {cycles} cycles at 60 fps)",
        drives.len()
    );
    println!("per-point max |disp| (mm):");
    for (i, name) in POINTS.iter().enumerate() {
        println!("  {name}: {:.3}", max_per_point[i] * 1000.0);
    }
    let idx = |n: &str| POINTS.iter().position(|&p| p == n).unwrap();
    for name in ["N3", "T1", "B3"] {
        let d = last[idx(name)];
        println!("final {name}: [{:.6}, {:.6}, {:.6}] m", d[0], d[1], d[2]);
    }
    let mesh = mesh_for_level(subdiv);
    println!(
        "subdivision level {subdiv}: {} verts, {} triangles, {} unique edges",
        mesh.pos_weights.len(),
        mesh.triangles.len(),
        mesh.unique_edges.len()
    );

    // Step-cost probe: 2,000 steps of the run cycle, best of 3.
    let mut best = f64::INFINITY;
    for _ in 0..3 {
        let mut probe = SwayModel::new(volume, condition, true, side, softness, damping)
            .map_err(|e| e.to_string())?;
        let t0 = Instant::now();
        for i in 0..2000 {
            let k = i % drives.len();
            probe
                .step_coords(1.0 / 60.0, drives[k], arms[k])
                .map_err(|e| e.to_string())?;
        }
        let per = t0.elapsed().as_secs_f64() / 2000.0;
        if per < best {
            best = per;
        }
    }
    println!(
        "step cost: {:.2} us/step (60 Hz frame budget 16666.67 us)",
        best * 1e6
    );
    Ok(())
}

/// The lab surface (the shell mechanism, ported into the
/// by-hand surface): with `--lab`, the trial reads one JSON
/// command per line from stdin and writes one JSON result per
/// line to stdout. Commands mirror the lab's verb set —
/// configure/config, bounce, impulse, begin_hold, move_hold,
/// release_hold, press_contacts, step, reset, rest, snapshot,
/// geometry, pinch, freehand, and (with the `render` feature)
/// render — over the 2D physics lab and the gesture
/// recognizers. The sway presets above remain the default
/// mode.
fn lab() -> Result<(), String> {
    use mammory::gesture::Point2;
    use mammory::physics::{ContactPoint, LabConfig, LabPhysics, Side};
    use serde_json::{Value, json};
    use std::io::BufRead;

    let mut sim = LabPhysics::new(LabConfig::default()).map_err(|e| e.to_string())?;
    let mut pinch = mammory::PinchRecognizer::new();
    let mut freehand = mammory::FreehandRecognizer::new();
    let stdin = std::io::stdin();
    let mut out = String::new();
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let cmd: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                out.push_str(&json!({"ok": false, "error": format!("bad json: {e}")}).to_string());
                out.push('\n');
                continue;
            }
        };
        let verb = cmd.get("cmd").and_then(Value::as_str).unwrap_or("");
        let result: Result<Value, String> = (|| {
            let snapshot =
                |sim: &LabPhysics| serde_json::to_value(sim.snapshot()).map_err(|e| e.to_string());
            match verb {
                "configure" => {
                    let cur = sim.config();
                    let getf = |k: &str, d: f64| cmd.get(k).and_then(Value::as_f64).unwrap_or(d);
                    let getb = |k: &str, d: bool| cmd.get(k).and_then(Value::as_bool).unwrap_or(d);
                    let cfg = LabConfig {
                        size: getf("size", cur.size),
                        stiffness: getf("stiffness", cur.stiffness),
                        reduced_motion: getb("reduced_motion", cur.reduced_motion),
                        full_motion: getb("full_motion", cur.full_motion),
                        show_mesh: getb("show_mesh", cur.show_mesh),
                    };
                    sim.set_config(cfg).map_err(|e| e.to_string())?;
                    serde_json::to_value(sim.config()).map_err(|e| e.to_string())
                }
                "config" => serde_json::to_value(sim.config()).map_err(|e| e.to_string()),
                "geometry" => serde_json::to_value(sim.geometry()).map_err(|e| e.to_string()),
                "bounce" => {
                    let side =
                        Side::parse(cmd.get("side").and_then(Value::as_str).unwrap_or("both"))
                            .map_err(|e| e.to_string())?;
                    sim.bounce(side);
                    snapshot(&sim)
                }
                "impulse" => {
                    let side =
                        Side::parse(cmd.get("side").and_then(Value::as_str).unwrap_or("both"))
                            .map_err(|e| e.to_string())?;
                    let amount = cmd.get("amount").and_then(Value::as_f64).unwrap_or(1.0);
                    sim.impulse(side, amount);
                    snapshot(&sim)
                }
                "begin_hold" => {
                    sim.begin_hold(cmd.get("stage_x").and_then(Value::as_f64).unwrap_or(0.0));
                    snapshot(&sim)
                }
                "move_hold" => {
                    sim.move_hold(cmd.get("stage_x").and_then(Value::as_f64).unwrap_or(0.0));
                    snapshot(&sim)
                }
                "release_hold" => {
                    sim.release_hold();
                    snapshot(&sim)
                }
                "press_contacts" => {
                    let contacts: Vec<ContactPoint> = serde_json::from_value(
                        cmd.get("contacts").cloned().unwrap_or(Value::Array(vec![])),
                    )
                    .map_err(|e| e.to_string())?;
                    let visible = cmd
                        .get("hand_visible")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    sim.press_contacts(&contacts, visible)
                        .map_err(|e| e.to_string())?;
                    snapshot(&sim)
                }
                "step" => {
                    let dt = cmd.get("dt").and_then(Value::as_f64).unwrap_or(1.0 / 60.0);
                    let steps = cmd.get("steps").and_then(Value::as_u64).unwrap_or(1);
                    for _ in 0..steps {
                        sim.step(dt).map_err(|e| e.to_string())?;
                    }
                    snapshot(&sim)
                }
                "reset" => {
                    sim.reset();
                    snapshot(&sim)
                }
                "rest" => {
                    sim.rest();
                    snapshot(&sim)
                }
                "snapshot" => snapshot(&sim),
                "pinch" => {
                    let landmarks: Option<Vec<Point2>> = match cmd.get("landmarks") {
                        None | Some(Value::Null) => None,
                        Some(v) => {
                            Some(serde_json::from_value(v.clone()).map_err(|e| e.to_string())?)
                        }
                    };
                    let time_ms = cmd.get("time_ms").and_then(Value::as_f64).unwrap_or(0.0);
                    let aspect = cmd.get("aspect").and_then(Value::as_f64).unwrap_or(1.0);
                    let out = pinch
                        .sample(landmarks.as_deref(), time_ms, aspect)
                        .map_err(|e| e.to_string())?;
                    serde_json::to_value(out).map_err(|e| e.to_string())
                }
                "freehand" => {
                    let hands: Vec<Vec<Point2>> = serde_json::from_value(
                        cmd.get("hands").cloned().unwrap_or(Value::Array(vec![])),
                    )
                    .map_err(|e| e.to_string())?;
                    let time_ms = cmd.get("time_ms").and_then(Value::as_f64).unwrap_or(0.0);
                    let out = freehand
                        .sample(&hands, time_ms, sim.geometry())
                        .map_err(|e| e.to_string())?;
                    serde_json::to_value(out).map_err(|e| e.to_string())
                }
                "render" => {
                    let width = cmd.get("width").and_then(Value::as_u64).unwrap_or(320) as u32;
                    let height = cmd.get("height").and_then(Value::as_u64).unwrap_or(200) as u32;
                    render_command(&sim, width, height)
                }
                other => Err(format!("unknown lab command {other:?}")),
            }
        })();
        let envelope = match result {
            Ok(v) => json!({"ok": true, "result": v}),
            Err(e) => json!({"ok": false, "error": e}),
        };
        out.push_str(&envelope.to_string());
        out.push('\n');
    }
    print!("{out}");
    Ok(())
}

#[cfg(feature = "render")]
fn render_command(
    sim: &mammory::LabPhysics,
    width: u32,
    height: u32,
) -> Result<serde_json::Value, String> {
    use sha2::{Digest, Sha256};
    let frame =
        mammory::render::render_lab_rgba(sim, width, height, &[]).map_err(|e| e.to_string())?;
    let digest = Sha256::digest(&frame);
    let hash: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    let nonzero_alpha = frame.chunks(4).filter(|px| px[3] > 0).count();
    Ok(serde_json::json!({
        "width": width,
        "height": height,
        "bytes": frame.len(),
        "sha256": hash,
        "nonzero_alpha": nonzero_alpha,
    }))
}

#[cfg(not(feature = "render"))]
fn render_command(
    _sim: &mammory::LabPhysics,
    _width: u32,
    _height: u32,
) -> Result<serde_json::Value, String> {
    Err("render command needs the `render` feature (rebuild with --features render)".to_owned())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("mammory-trial: {msg}");
            ExitCode::FAILURE
        }
    }
}
