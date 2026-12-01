//! Finish tranche tool (finish programme, drift
//! item T3): the per-girl finish steps as one
//! callable verb — the texel-exact census gate set,
//! the append-only occlusionTexture bind with
//! flood-fill-to-white surgery, and the gate (e)
//! accessor byte-identity verify. These were
//! lane-local Python scripts in the Prima pilot
//! (uv2_census.py / glb_surgery.py / glb_diff.py);
//! `torogao_render3d::finish` is their promotion.
//!
//!   render3d-finish census --in GLB
//!       [--texcoord 2] [--grid 1024]
//!       [--mask-out PNG] [--record FILE]
//!   render3d-finish bind --in GLB --ao PNG --out GLB
//!       --materials Name[,Name...]
//!       [--texcoord 2] [--strength 1.0]
//!       [--image-name NAME] [--record FILE]
//!   render3d-finish verify --pin GLB --finished GLB
//!       [--record FILE]
//!
//! Every subcommand prints its record (format
//! render3d-finish/1) to stdout and, when --record is
//! given, writes it to that file. Exit codes: 0 = the
//! step ran and its gates pass; 2 = the step ran and a
//! gate fails (the record names it); 1 = refusal or
//! error (nothing was written but the record, when
//! the failure came after one could be formed —
//! refusals print to stderr and write no files).

use std::path::PathBuf;
use std::process::ExitCode;

use torogao_render3d::finish::{BindParams, bind_occlusion, census, verify_accessors};

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn emit_record(record: &serde_json::Value, args: &[String]) -> Result<(), String> {
    let text = serde_json::to_string_pretty(record).map_err(|e| e.to_string())?;
    println!("{text}");
    if let Some(path) = arg_value(args, "--record") {
        std::fs::write(&path, format!("{text}\n")).map_err(|e| e.to_string())?;
        println!("wrote {path}");
    }
    Ok(())
}

fn parse_u32(args: &[String], name: &str, default: u32) -> Result<u32, String> {
    match arg_value(args, name) {
        Some(v) => v
            .parse()
            .map_err(|e: std::num::ParseIntError| e.to_string()),
        None => Ok(default),
    }
}

fn cmd_census(args: &[String]) -> Result<ExitCode, String> {
    let in_path =
        PathBuf::from(arg_value(args, "--in").ok_or("usage: render3d-finish census --in GLB")?);
    let texcoord = parse_u32(args, "--texcoord", 2)?;
    let grid = parse_u32(args, "--grid", 1024)?;
    let bytes = std::fs::read(&in_path).map_err(|e| e.to_string())?;
    let report = census(&bytes, texcoord, grid, grid).map_err(|e| e.to_string())?;
    let groups: Vec<serde_json::Value> = report
        .groups
        .iter()
        .map(|g| {
            serde_json::json!({
                "group": g.group,
                "covered_texels": g.covered_texels,
                "coverage": g.coverage,
                "multi_claim_texels": g.multi_claim_texels,
                "multi_claim_fraction": g.multi_claim_fraction,
            })
        })
        .collect();
    let record = serde_json::json!({
        "format": "render3d-finish/1",
        "step": "census",
        "input": in_path.display().to_string(),
        "texcoord": report.texcoord,
        "grid": [report.grid_width, report.grid_height],
        "primitives_with_set": report.primitives_with_set,
        "primitives_without_set": report.primitives_without_set,
        "set_present": report.set_present,
        "groups": groups,
        "total": {
            "covered_texels": report.total_covered_texels,
            "coverage": report.total_coverage,
            "multi_claim_fraction": report.total_multi_claim_fraction,
        },
        "gates": {
            "multi_claim_max_per_group": torogao_render3d::finish::MULTI_CLAIM_FRACTION_MAX,
            "multi_claim_pass": report.multi_claim_gate_pass,
            "coverage_min_per_group": torogao_render3d::finish::COVERAGE_FRACTION_MIN,
            "coverage_failures": report.coverage_gate_failures,
            "pass": report.gate_pass,
        },
    });
    emit_record(&record, args)?;
    if let Some(mask_path) = arg_value(args, "--mask-out") {
        let mask_pixels: Vec<u8> = report.mask.iter().map(|&m| m * 255).collect();
        let png = torogao_render3d::finish::encode_gray_png(
            report.grid_width,
            report.grid_height,
            &mask_pixels,
        )
        .map_err(|e| e.to_string())?;
        std::fs::write(&mask_path, png).map_err(|e| e.to_string())?;
        println!("wrote {mask_path}");
    }
    Ok(if report.gate_pass {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    })
}

fn cmd_bind(args: &[String]) -> Result<ExitCode, String> {
    let in_path = PathBuf::from(arg_value(args, "--in").ok_or(
        "usage: render3d-finish bind --in GLB --ao PNG --out GLB --materials Name[,Name...]",
    )?);
    let ao_path = PathBuf::from(arg_value(args, "--ao").ok_or("--ao PNG is required")?);
    let out_path = PathBuf::from(arg_value(args, "--out").ok_or("--out GLB is required")?);
    let materials_raw =
        arg_value(args, "--materials").ok_or("--materials Name[,Name...] is required")?;
    let mut params = BindParams {
        material_names: materials_raw
            .split(',')
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .collect(),
        ..BindParams::default()
    };
    params.texcoord = parse_u32(args, "--texcoord", params.texcoord)?;
    if let Some(v) = arg_value(args, "--strength") {
        params.strength = v
            .parse()
            .map_err(|e: std::num::ParseFloatError| e.to_string())?;
    }
    if let Some(v) = arg_value(args, "--image-name") {
        params.image_name = v;
    }
    let bytes = std::fs::read(&in_path).map_err(|e| e.to_string())?;
    let ao_bytes = std::fs::read(&ao_path).map_err(|e| e.to_string())?;
    let (out_bytes, report) =
        bind_occlusion(&bytes, &ao_bytes, &params).map_err(|e| e.to_string())?;
    std::fs::write(&out_path, &out_bytes).map_err(|e| e.to_string())?;
    let materials: Vec<serde_json::Value> = report
        .materials_touched
        .iter()
        .map(|(index, name)| serde_json::json!({ "index": index, "name": name }))
        .collect();
    let record = serde_json::json!({
        "format": "render3d-finish/1",
        "step": "bind",
        "input": in_path.display().to_string(),
        "input_sha256": report.input_sha256,
        "ao": ao_path.display().to_string(),
        "output": out_path.display().to_string(),
        "output_sha256": report.output_sha256,
        "texcoord": params.texcoord,
        "strength": params.strength,
        "covered_texels": report.covered_texels,
        "ao_mean_covered": report.ao_mean_covered,
        "ao_frac_below_0.60_covered": report.ao_frac_below_0_60_covered,
        "ao_min_covered": report.ao_min_covered,
        "materials_touched": materials,
        "ao_image_index": report.ao_image_index,
        "ao_texture_index": report.ao_texture_index,
        "gates": {
            "contact_structure": {
                "mean_in": [torogao_render3d::finish::CONTACT_MEAN_MIN,
                            torogao_render3d::finish::CONTACT_MEAN_MAX],
                "below_level": torogao_render3d::finish::CONTACT_BELOW_LEVEL,
                "below_fraction_min": torogao_render3d::finish::CONTACT_BELOW_FRACTION_MIN,
                "pass": report.contact_gate_pass,
            },
        },
    });
    emit_record(&record, args)?;
    println!("wrote {}", out_path.display());
    Ok(if report.contact_gate_pass {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    })
}

fn cmd_verify(args: &[String]) -> Result<ExitCode, String> {
    let pin_path = PathBuf::from(
        arg_value(args, "--pin").ok_or("usage: render3d-finish verify --pin GLB --finished GLB")?,
    );
    let finished_path =
        PathBuf::from(arg_value(args, "--finished").ok_or("--finished GLB is required")?);
    let pin_bytes = std::fs::read(&pin_path).map_err(|e| e.to_string())?;
    let finished_bytes = std::fs::read(&finished_path).map_err(|e| e.to_string())?;
    let report = verify_accessors(&pin_bytes, &finished_bytes).map_err(|e| e.to_string())?;
    let differing: Vec<serde_json::Value> = report
        .differing
        .iter()
        .map(|d| serde_json::json!({ "index": d.index, "role": d.role }))
        .collect();
    let record = serde_json::json!({
        "format": "render3d-finish/1",
        "step": "verify",
        "pin": pin_path.display().to_string(),
        "finished": finished_path.display().to_string(),
        "pin_accessors": report.pin_accessors,
        "finished_accessors": report.finished_accessors,
        "differing": differing,
        "gates": {
            "rig_preservation_byte_identity": report.identical,
            "pass": report.identical,
        },
    });
    emit_record(&record, args)?;
    Ok(if report.identical {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    })
}

fn run() -> Result<ExitCode, String> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("census") => cmd_census(&args),
        Some("bind") => cmd_bind(&args),
        Some("verify") => cmd_verify(&args),
        _ => Err(
            "usage: render3d-finish <census|bind|verify> [flags] — see the module docs".to_string(),
        ),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(detail) => {
            eprintln!("render3d-finish: {detail}");
            ExitCode::FAILURE
        }
    }
}
