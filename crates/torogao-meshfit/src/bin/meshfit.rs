//! meshfit — the conversion middle's command line.
//!
//! Subcommands:
//! - `intake <file.glb> [variance-note]` — S0 freeze record as
//!   JSON on stdout.
//! - `run --donor D --base B --anchors A.json --plan P.json
//!   [--conformed C] [--units-per-metre 1.0] [--twin]
//!   --out export.glb --manifest m.json --gates g.json` — the
//!   full S0–S6 pass; writes the export, manifest, and gate
//!   record. Exit code 2 when any gate FAILs (the artefacts are
//!   still written — a failed gate is a record, not a crash).
//! - `frames <dir> --select N` — video route 1 frame census +
//!   selection record as JSON.
//! - `meshroom-probe` — video route 2 install state as JSON.
//! - `generate --comfy URL --image NAME --seed-structure N
//!   --seed-shape N --prefix P --out file.glb` — torogao-owned
//!   TRELLIS.2 generation through ComfyUI's API; the output is
//!   written raw and its S0 freeze record printed.

use std::collections::HashMap;
use std::process::ExitCode;

use torogao_meshfit::census::{self, FrozenInput};
use torogao_meshfit::disposition::DispositionPlan;
use torogao_meshfit::frameselect;
use torogao_meshfit::generate::{ComfyClient, GenerationRequest};
use torogao_meshfit::photogrammetry;
use torogao_meshfit::pipeline::{PipelineInputs, run_pipeline, twin_check};
use torogao_meshfit::skeleton::AnchorSet;

type CliResult<T> = Result<T, String>;

fn io_read(path: &str) -> CliResult<Vec<u8>> {
    std::fs::read(path).map_err(|err| format!("read {path}: {err}"))
}

fn io_write(path: &str, bytes: &[u8]) -> CliResult<()> {
    std::fs::write(path, bytes).map_err(|err| format!("write {path}: {err}"))
}

fn intake_file(path: &str, note: &str) -> CliResult<FrozenInput> {
    let bytes = io_read(path)?;
    census::intake(&bytes, path, note).map_err(|err| err.to_string())
}

fn parse_flags(args: &[String]) -> HashMap<String, String> {
    let mut flags = HashMap::new();
    let mut index = 0;
    while index < args.len() {
        if args[index].starts_with("--") {
            let next = args.get(index + 1);
            match next {
                Some(value) if !value.starts_with("--") => {
                    flags.insert(args[index].clone(), value.clone());
                    index += 2;
                }
                _ => {
                    // Boolean flag (e.g. --twin): present, no value.
                    flags.insert(args[index].clone(), String::new());
                    index += 1;
                }
            }
        } else {
            index += 1;
        }
    }
    flags
}

fn flag<'a>(flags: &'a HashMap<String, String>, name: &str) -> CliResult<&'a str> {
    flags
        .get(&format!("--{name}"))
        .map(String::as_str)
        .ok_or_else(|| format!("missing --{name}"))
}

fn print_json<T: serde::Serialize>(value: &T) -> CliResult<()> {
    let text = serde_json::to_string_pretty(value).map_err(|err| err.to_string())?;
    println!("{text}");
    Ok(())
}

fn cmd_intake(args: &[String]) -> CliResult<()> {
    let path = args
        .first()
        .ok_or("usage: meshfit intake <file.glb> [variance-note]")?;
    let note = args
        .get(1)
        .map(String::as_str)
        .unwrap_or("not a generator output");
    let frozen = intake_file(path, note)?;
    print_json(&frozen.record)
}

fn cmd_run(args: &[String]) -> CliResult<u8> {
    let flags = parse_flags(args);
    let donor = intake_file(
        flag(&flags, "donor")?,
        "generator output (frozen at intake)",
    )?;
    let base = intake_file(flag(&flags, "base")?, "not a generator output")?;
    let conformed = match flags.get("--conformed") {
        Some(path) => Some(intake_file(path, "Blender conform stage output")?),
        None => None,
    };
    let anchors: AnchorSet = serde_json::from_slice(&io_read(flag(&flags, "anchors")?)?)
        .map_err(|err| format!("anchors JSON: {err}"))?;
    let plan: DispositionPlan = serde_json::from_slice(&io_read(flag(&flags, "plan")?)?)
        .map_err(|err| format!("plan JSON: {err}"))?;
    let units_per_metre = flags
        .get("--units-per-metre")
        .map(|value| value.parse::<f32>())
        .transpose()
        .map_err(|_| "--units-per-metre is not a number".to_string())?
        .unwrap_or(1.0);
    let inputs = PipelineInputs {
        donor,
        base,
        plan,
        anchors,
        conformed,
        units_per_metre,
    };
    let output = if flags.contains_key("--twin") {
        twin_check(&inputs)
    } else {
        run_pipeline(&inputs)
    }
    .map_err(|err| err.to_string())?;
    io_write(flag(&flags, "out")?, &output.export_bytes)?;
    io_write(
        flag(&flags, "manifest")?,
        serde_json::to_string_pretty(&output.manifest)
            .map_err(|err| err.to_string())?
            .as_bytes(),
    )?;
    io_write(
        flag(&flags, "gates")?,
        serde_json::to_string_pretty(&output.gates)
            .map_err(|err| err.to_string())?
            .as_bytes(),
    )?;
    print_json(&output.gates)?;
    Ok(if output.gates.no_failures() { 0 } else { 2 })
}

fn cmd_targetset(args: &[String]) -> CliResult<()> {
    let path = args
        .first()
        .ok_or("usage: meshfit targetset <rig.glb>")?;
    let frozen = intake_file(path, "not a generator output")?;
    let set = torogao_meshfit::targetset::TargetSet::from_rig(&frozen)
        .map_err(|err| err.to_string())?;
    print_json(&set)
}

fn merged_geometry(frozen: &torogao_meshfit::census::FrozenInput) -> (Vec<[f32; 3]>, Vec<u32>) {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    for part in &frozen.parts {
        let base = positions.len() as u32;
        positions.extend_from_slice(&part.data.positions);
        indices.extend(part.data.indices.iter().map(|index| index + base));
    }
    (positions, indices)
}

fn cmd_proportions(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let rig = intake_file(flag(&flags, "rig")?, "not a generator output")?;
    let donor = intake_file(flag(&flags, "donor")?, "generator output (frozen at intake)")?;
    let set = torogao_meshfit::targetset::TargetSet::from_rig(&rig)
        .map_err(|err| err.to_string())?;
    let fraction = |suffix: &str| -> CliResult<f32> {
        set.joints
            .iter()
            .find(|joint| joint.name == suffix || joint.name.ends_with(&format!(":{suffix}")))
            .map(|joint| joint.height_fraction)
            .ok_or_else(|| format!("rig has no joint *:{suffix}"))
    };
    let fractions = torogao_meshfit::measure::JointFractions {
        shoulder: (fraction("LeftShoulder")? + fraction("RightShoulder")?) / 2.0,
        hip: fraction("Hips")?,
        bust: fraction("Spine2")?,
        hand: (fraction("LeftHand")? + fraction("RightHand")?) / 2.0,
    };
    let (rig_positions, rig_indices) = merged_geometry(&rig);
    let (donor_positions, donor_indices) = merged_geometry(&donor);
    let proportions = torogao_meshfit::measure::measure_proportions(
        (&donor_positions, &donor_indices),
        (&rig_positions, &rig_indices),
        &fractions,
    );
    let identity = torogao_meshfit::measure::measure_identity(
        (&donor_positions, &donor_indices),
        (&rig_positions, &rig_indices),
        &[],
    );
    print_json(&serde_json::json!({
        "joint_fractions_used": {
            "shoulder": fractions.shoulder, "hip": fractions.hip,
            "bust": fractions.bust, "hand": fractions.hand,
        },
        "identity_iou": {
            "front": identity.front_iou, "side": identity.side_iou, "back": identity.back_iou,
        },
        "proportions": proportions,
    }))
}

fn cmd_frames(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let directory = args
        .first()
        .ok_or("usage: meshfit frames <dir> --select N")?;
    let select: usize = flag(&flags, "select")?
        .parse()
        .map_err(|_| "--select is not a number".to_string())?;
    let mut names: Vec<String> = std::fs::read_dir(directory)
        .map_err(|err| format!("read dir {directory}: {err}"))?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.to_ascii_lowercase().ends_with(".png"))
        .collect();
    names.sort();
    let mut census_rows = Vec::new();
    for name in &names {
        let bytes = io_read(&format!("{directory}/{name}"))?;
        census_rows.push(frameselect::census_frame(name, &bytes).map_err(|err| err.to_string())?);
    }
    let record = frameselect::select_frames(census_rows, select).map_err(|err| err.to_string())?;
    print_json(&record)
}

fn cmd_generate(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let client = ComfyClient::new(flag(&flags, "comfy")?).map_err(|err| err.to_string())?;
    let request = GenerationRequest {
        input_image: flag(&flags, "image")?.to_string(),
        seed_structure: flag(&flags, "seed-structure")?
            .parse()
            .map_err(|_| "--seed-structure is not a number".to_string())?,
        seed_shape: flag(&flags, "seed-shape")?
            .parse()
            .map_err(|_| "--seed-shape is not a number".to_string())?,
        output_prefix: flag(&flags, "prefix")?.to_string(),
    };
    let output =
        torogao_meshfit::generate::generate(&client, &request).map_err(|err| err.to_string())?;
    io_write(flag(&flags, "out")?, &output.glb_bytes)?;
    let frozen = census::intake(
        &output.glb_bytes,
        &output.output_filename,
        "TRELLIS.2 via torogao-owned workflow (see generate.rs); variance per generator version",
    )
    .map_err(|err| err.to_string())?;
    print_json(&serde_json::json!({
        "prompt_id": output.prompt_id,
        "workflow_sha256": output.workflow_sha256,
        "freeze": frozen.record,
    }))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first() else {
        eprintln!("usage: meshfit <intake|run|frames|meshroom-probe|generate> ...");
        return ExitCode::from(1);
    };
    let rest = &args[1..];
    let result: CliResult<u8> = match command.as_str() {
        "intake" => cmd_intake(rest).map(|()| 0),
        "targetset" => cmd_targetset(rest).map(|()| 0),
        "proportions" => cmd_proportions(rest).map(|()| 0),
        "run" => cmd_run(rest),
        "frames" => cmd_frames(rest).map(|()| 0),
        "meshroom-probe" => print_json(&photogrammetry::probe()).map(|()| 0),
        "generate" => cmd_generate(rest).map(|()| 0),
        other => Err(format!("unknown subcommand {other}")),
    };
    match result {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            eprintln!("meshfit: {message}");
            ExitCode::from(1)
        }
    }
}
