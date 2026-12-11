//! Trial CLI for the clean-room Mixamo-convention control-rig
//! builder (see `torogao_meshfit::mixamo_ctrl`).
//!
//! Subcommands:
//! - `gate --dump D [--out J]`: the normalisation gate verdict
//!   (conforming / normalised / refused-by-name); writes the
//!   normalised dump when --out is given.
//! - `build --dump D --out R [--ik-arms 0|1] [--ik-legs 0|1]`:
//!   build a rig description from a skeleton dump.
//! - `verify --dump D --rig R`: structural verification; exit 1 on
//!   any problem.
//! - `fit --glb G --anchors A --out J`: fit the canonical skeleton
//!   to measured anchors on a mesh-only GLB (stand-in deform rigs).
//! - `judge --envelope E --candidate C`: the estate bend-battery
//!   judgement of a candidate sidecar against an envelope sidecar.

use std::process::ExitCode;

use torogao_meshfit::battery::{BatteryRecord, judge_battery};
use torogao_meshfit::mixamo_ctrl::{
    BuildOptions, RigDescription, SkeletonDump, build_rig, verify_rig,
};
use torogao_meshfit::mixamo_norm::{GateVerdict, gate};
use torogao_meshfit::skeleton::{AnchorSet, fit_skeleton};

fn arg(args: &[String], key: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == key).map(|w| w[1].clone())
}

fn flag(args: &[String], key: &str) -> bool {
    arg(args, key).map(|v| v != "0").unwrap_or(true)
}

fn build(args: &[String]) -> Result<(), String> {
    let dump_path = arg(args, "--dump").ok_or("build needs --dump")?;
    let out_path = arg(args, "--out").ok_or("build needs --out")?;
    let text = std::fs::read_to_string(&dump_path).map_err(|e| e.to_string())?;
    let dump: SkeletonDump = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let dump = apply_gate(dump)?;
    let opts = BuildOptions {
        ik_arms: flag(args, "--ik-arms"),
        ik_legs: flag(args, "--ik-legs"),
    };
    let rig = build_rig(&dump, opts);
    let json = serde_json::to_string_pretty(&rig).map_err(|e| e.to_string())?;
    std::fs::write(&out_path, json).map_err(|e| e.to_string())?;
    println!(
        "BUILD_OK bones={} constraints={} drivers={} properties={} adjustments={}",
        rig.bones.len(),
        rig.constraints.len(),
        rig.drivers.len(),
        rig.properties.len(),
        rig.deform_adjustments.len()
    );
    Ok(())
}

/// Run the normalisation gate (mixamo_norm) over a parsed dump.
/// Refusal aborts the build with every non-conformity named —
/// the generator never silently consumes an out-of-convention
/// skeleton.
fn apply_gate(dump: SkeletonDump) -> Result<SkeletonDump, String> {
    let (verdict, normalised) = gate(&dump);
    match &verdict {
        GateVerdict::Conforming { notes } => {
            for n in notes {
                println!("GATE_NOTE {n}");
            }
            println!("GATE CONFORMING");
            Ok(normalised)
        }
        GateVerdict::Normalised { conversions, notes } => {
            for c in conversions {
                println!("GATE_CONVERT {c}");
            }
            for n in notes {
                println!("GATE_NOTE {n}");
            }
            println!("GATE NORMALISED conversions={}", conversions.len());
            Ok(normalised)
        }
        GateVerdict::Refused { reasons } => {
            for r in reasons {
                println!("GATE_REFUSED {r}");
            }
            Err(format!(
                "input refused by the normalisation gate ({} non-conformities)",
                reasons.len()
            ))
        }
    }
}

fn gate_cmd(args: &[String]) -> Result<(), String> {
    let dump_path = arg(args, "--dump").ok_or("gate needs --dump")?;
    let text = std::fs::read_to_string(&dump_path).map_err(|e| e.to_string())?;
    let dump: SkeletonDump = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let (verdict, normalised) = gate(&dump);
    println!(
        "{}",
        serde_json::to_string_pretty(&verdict).map_err(|e| e.to_string())?
    );
    if let GateVerdict::Refused { .. } = verdict {
        return Err("input refused by the normalisation gate".to_string());
    }
    if let Some(out_path) = arg(args, "--out") {
        let json = serde_json::to_string_pretty(&normalised).map_err(|e| e.to_string())?;
        std::fs::write(&out_path, json).map_err(|e| e.to_string())?;
        println!("GATE_DUMP_WRITTEN {out_path}");
    }
    Ok(())
}

fn verify(args: &[String]) -> Result<(), String> {
    let dump_path = arg(args, "--dump").ok_or("verify needs --dump")?;
    let rig_path = arg(args, "--rig").ok_or("verify needs --rig")?;
    let dump: SkeletonDump =
        serde_json::from_str(&std::fs::read_to_string(&dump_path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    let rig: RigDescription =
        serde_json::from_str(&std::fs::read_to_string(&rig_path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    let problems = verify_rig(&rig, &dump);
    for p in &problems {
        println!("PROBLEM {}", p);
    }
    println!(
        "VERIFY_{} problems={}",
        if problems.is_empty() { "PASS" } else { "FAIL" },
        problems.len()
    );
    if problems.is_empty() {
        Ok(())
    } else {
        Err("structural verification failed".to_string())
    }
}

fn fit(args: &[String]) -> Result<(), String> {
    let glb_path = arg(args, "--glb").ok_or("fit needs --glb")?;
    let anchors_path = arg(args, "--anchors").ok_or("fit needs --anchors")?;
    let out_path = arg(args, "--out").ok_or("fit needs --out")?;
    let height: f32 = arg(args, "--height")
        .ok_or("fit needs --height")?
        .parse()
        .map_err(|e: std::num::ParseFloatError| e.to_string())?;
    let bytes = std::fs::read(&glb_path).map_err(|e| e.to_string())?;
    use sha2::Digest;
    let hash = format!("sha256:{}", hex(&sha2::Sha256::digest(&bytes)));
    let anchors_text = std::fs::read_to_string(&anchors_path).map_err(|e| e.to_string())?;
    let anchors: AnchorSet = serde_json::from_str(&anchors_text).map_err(|e| e.to_string())?;
    let fitted = fit_skeleton(&anchors, &hash, height).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(&fitted).map_err(|e| e.to_string())?;
    std::fs::write(&out_path, json).map_err(|e| e.to_string())?;
    println!(
        "FIT_OK joints={} residuals={} max_residual_frac={:.4}",
        fitted.joints.len(),
        fitted.residuals.len(),
        fitted.max_residual_frac
    );
    Ok(())
}

fn judge(args: &[String]) -> Result<(), String> {
    let env_path = arg(args, "--envelope").ok_or("judge needs --envelope")?;
    let cand_path = arg(args, "--candidate").ok_or("judge needs --candidate")?;
    let envelope: BatteryRecord =
        serde_json::from_str(&std::fs::read_to_string(&env_path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    let candidate: BatteryRecord =
        serde_json::from_str(&std::fs::read_to_string(&cand_path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    let entry = judge_battery(&candidate, &envelope);
    println!("JUDGE {}", entry.status);
    println!("  {}", entry.detail);
    println!("  {}", entry.measurements);
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{:02x}", b));
    }
    out
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("build") => build(&args),
        Some("gate") => gate_cmd(&args),
        Some("verify") => verify(&args),
        Some("fit") => fit(&args),
        Some("judge") => judge(&args),
        _ => Err("usage: mixamo-ctrl <build|verify|fit|judge> [args]".to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ERROR {}", e);
            ExitCode::FAILURE
        }
    }
}
