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
    let path = args.first().ok_or("usage: meshfit targetset <rig.glb>")?;
    let frozen = intake_file(path, "not a generator output")?;
    let set =
        torogao_meshfit::targetset::TargetSet::from_rig(&frozen).map_err(|err| err.to_string())?;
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
    let donor = intake_file(
        flag(&flags, "donor")?,
        "generator output (frozen at intake)",
    )?;
    let set =
        torogao_meshfit::targetset::TargetSet::from_rig(&rig).map_err(|err| err.to_string())?;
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

fn parse_kv_f32(text: &str) -> CliResult<std::collections::HashMap<String, f32>> {
    let mut map = std::collections::HashMap::new();
    for pair in text.split(',') {
        let (key, value) = pair
            .split_once('=')
            .ok_or_else(|| format!("expected k=v pair, got {pair}"))?;
        map.insert(
            key.to_string(),
            value
                .parse::<f32>()
                .map_err(|_| format!("{value} is not a number"))?,
        );
    }
    Ok(map)
}

fn stage1_from_flags(
    flags: &std::collections::HashMap<String, String>,
) -> CliResult<torogao_meshfit::regions::ViewStage1> {
    match flags.get("--stage1") {
        None => Ok(torogao_meshfit::regions::ViewStage1::default()),
        Some(text) => {
            let map = parse_kv_f32(text)?;
            Ok(torogao_meshfit::regions::ViewStage1 {
                shoulder: map.get("shoulder").copied(),
                bust: map.get("bust").copied(),
                hip: map.get("hip").copied(),
            })
        }
    }
}

fn joint_fractions(
    set: &torogao_meshfit::targetset::TargetSet,
) -> CliResult<torogao_meshfit::measure::JointFractions> {
    let fraction = |suffix: &str| -> CliResult<f32> {
        set.joints
            .iter()
            .find(|joint| joint.name == suffix || joint.name.ends_with(&format!(":{suffix}")))
            .map(|joint| joint.height_fraction)
            .ok_or_else(|| format!("rig has no joint *:{suffix}"))
    };
    Ok(torogao_meshfit::measure::JointFractions {
        shoulder: (fraction("LeftShoulder")? + fraction("RightShoulder")?) / 2.0,
        hip: fraction("Hips")?,
        bust: fraction("Spine2")?,
        hand: (fraction("LeftHand")? + fraction("RightHand")?) / 2.0,
    })
}

fn cmd_regions(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let rig = intake_file(flag(&flags, "rig")?, "not a generator output")?;
    let donor = intake_file(
        flag(&flags, "donor")?,
        "generator output (frozen at intake)",
    )?;
    let set =
        torogao_meshfit::targetset::TargetSet::from_rig(&rig).map_err(|err| err.to_string())?;
    let fractions = joint_fractions(&set)?;
    let (rig_positions, rig_indices) = merged_geometry(&rig);
    let (donor_positions, donor_indices) = merged_geometry(&donor);
    let proportions = torogao_meshfit::measure::measure_proportions(
        (&donor_positions, &donor_indices),
        (&rig_positions, &rig_indices),
        &fractions,
    );
    let (front, back, side) = match flags.get("--iou") {
        Some(text) => {
            let map = parse_kv_f32(text)?;
            (
                *map.get("front").ok_or("--iou needs front=")?,
                *map.get("back").ok_or("--iou needs back=")?,
                *map.get("side").ok_or("--iou needs side=")?,
            )
        }
        None => {
            let identity = torogao_meshfit::measure::measure_identity(
                (&donor_positions, &donor_indices),
                (&rig_positions, &rig_indices),
                &[],
            );
            (identity.front_iou, identity.back_iou, identity.side_iou)
        }
    };
    let screen = torogao_meshfit::regions::screen_donor(front, back, side);
    let regions =
        torogao_meshfit::regions::disposition_regions(&proportions, &stage1_from_flags(&flags)?);
    print_json(&serde_json::json!({
        "screen": screen,
        "regions": regions,
        "proportions": proportions,
    }))
}

fn cmd_conform(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let rig = intake_file(flag(&flags, "rig")?, "not a generator output")?;
    let donor = intake_file(
        flag(&flags, "donor")?,
        "generator output (frozen at intake)",
    )?;
    let set =
        torogao_meshfit::targetset::TargetSet::from_rig(&rig).map_err(|err| err.to_string())?;
    let fractions = joint_fractions(&set)?;
    let (rig_positions, rig_indices) = merged_geometry(&rig);
    let (donor_positions, donor_indices) = merged_geometry(&donor);
    let proportions = torogao_meshfit::measure::measure_proportions(
        (&donor_positions, &donor_indices),
        (&rig_positions, &rig_indices),
        &fractions,
    );
    let regions =
        torogao_meshfit::regions::disposition_regions(&proportions, &stage1_from_flags(&flags)?);
    let rig_body = rig
        .parts
        .iter()
        .filter(|part| part.data.joints.is_some())
        .max_by_key(|part| part.data.positions.len())
        .ok_or("rig has no skinned part to conform")?;
    let donor_body = donor
        .parts
        .iter()
        .max_by_key(|part| part.data.positions.len())
        .ok_or("donor has no parts")?;
    let (conformed, record) = torogao_meshfit::conform::proportion_locked_conform(
        &rig_body.data,
        &donor_body.data,
        &set,
        &regions,
    );
    // Serialize the conformed body as a single-part GLB.
    let mut sink = torogao_meshfit::glb_build::BinSink::new();
    let position_accessor = sink.accessor_vec3(&conformed.positions);
    let normal_accessor = conformed
        .normals
        .as_ref()
        .map(|normals| sink.accessor_vec3(normals));
    let uv_accessor = conformed.uvs.as_ref().map(|uvs| sink.accessor_vec2(uvs));
    let index_accessor = sink.accessor_indices(&conformed.indices);
    let mut attributes = serde_json::json!({ "POSITION": position_accessor });
    if let Some(accessor) = normal_accessor {
        attributes["NORMAL"] = serde_json::json!(accessor);
    }
    if let Some(accessor) = uv_accessor {
        attributes["TEXCOORD_0"] = serde_json::json!(accessor);
    }
    let bin_length = sink.bin().len();
    let document = serde_json::json!({
        "asset": { "version": "2.0", "generator": "torogao-meshfit conform" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": "conformed-body", "mesh": 0 }],
        "meshes": [{
            "name": "conformed-body",
            "primitives": [{ "attributes": attributes, "indices": index_accessor }],
        }],
        "buffers": [{ "byteLength": bin_length.div_ceil(4) * 4 }],
        "bufferViews": sink.buffer_views(),
        "accessors": sink.accessors(),
    });
    let glb = torogao_meshfit::glb::GlbDocument {
        json: document,
        bin: sink.bin().to_vec(),
    };
    io_write(flag(&flags, "out")?, &glb.to_bytes())?;
    io_write(
        flag(&flags, "record-out")?,
        serde_json::to_string_pretty(&serde_json::json!({
            "conform": record,
            "regions": regions,
            "proportions": proportions,
        }))
        .map_err(|err| err.to_string())?
        .as_bytes(),
    )?;
    print_json(&record)
}

fn cmd_run_target(args: &[String]) -> CliResult<u8> {
    let flags = parse_flags(args);
    let donor = intake_file(
        flag(&flags, "donor")?,
        "generator output (frozen at intake)",
    )?;
    let rig = intake_file(flag(&flags, "rig")?, "not a generator output")?;
    let conformed = match flags.get("--conformed") {
        Some(path) => Some(intake_file(path, "proportion-locked conform output")?),
        None => None,
    };
    let plan: DispositionPlan = serde_json::from_slice(&io_read(flag(&flags, "plan")?)?)
        .map_err(|err| format!("plan JSON: {err}"))?;
    let units_per_metre = flags
        .get("--units-per-metre")
        .map(|value| value.parse::<f32>())
        .transpose()
        .map_err(|_| "--units-per-metre is not a number".to_string())?
        .unwrap_or(1.0);
    let target_set =
        torogao_meshfit::targetset::TargetSet::from_rig(&rig).map_err(|err| err.to_string())?;
    let inputs = torogao_meshfit::pipeline::TargetPipelineInputs {
        donor,
        rig,
        target_set,
        plan,
        conformed,
        units_per_metre,
    };
    let output = if flags.contains_key("--twin") {
        torogao_meshfit::pipeline::twin_check_target(&inputs)
    } else {
        torogao_meshfit::pipeline::run_pipeline_target(&inputs)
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

fn cmd_battery(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let rig_path = flag(&flags, "rig")?;
    let rig = intake_file(rig_path, "not a generator output")?;
    let set =
        torogao_meshfit::targetset::TargetSet::from_rig(&rig).map_err(|err| err.to_string())?;
    let record = torogao_meshfit::battery::run_battery(
        std::path::Path::new(rig_path),
        std::path::Path::new(flag(&flags, "out-dir")?),
        std::path::Path::new(flag(&flags, "sidecar")?),
        &set,
    )
    .map_err(|err| err.to_string())?;
    match flags.get("--envelope") {
        None => print_json(&record),
        Some(envelope_path) => {
            let envelope: torogao_meshfit::battery::BatteryRecord =
                serde_json::from_slice(&io_read(envelope_path)?)
                    .map_err(|err| format!("envelope JSON: {err}"))?;
            let entry = torogao_meshfit::battery::judge_battery(&record, &envelope);
            print_json(&serde_json::json!({ "battery": record, "m3": entry }))
        }
    }
}

fn cmd_facestate(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let rig = intake_file(flag(&flags, "rig")?, "not a generator output")?;
    let set =
        torogao_meshfit::targetset::TargetSet::from_rig(&rig).map_err(|err| err.to_string())?;
    let report = torogao_meshfit::facestate::measure_facestate(&rig, &set);
    match flags.get("--compare") {
        None => print_json(&report),
        Some(other_path) => {
            let other = intake_file(other_path, "not a generator output")?;
            let other_set = torogao_meshfit::targetset::TargetSet::from_rig(&other)
                .map_err(|err| err.to_string())?;
            let other_report = torogao_meshfit::facestate::measure_facestate(&other, &other_set);
            let findings =
                torogao_meshfit::facestate::compare_facestate(&report, &other_report, 0.25);
            print_json(&serde_json::json!({
                "report": report,
                "compared_against": other_report.artefact_sha256,
                "findings": findings,
            }))
        }
    }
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
        eprintln!(
            "usage: meshfit <intake|run|run-target|targetset|proportions|regions|conform|battery|facestate|frames|meshroom-probe|generate> ..."
        );
        return ExitCode::from(1);
    };
    let rest = &args[1..];
    let result: CliResult<u8> = match command.as_str() {
        "intake" => cmd_intake(rest).map(|()| 0),
        "targetset" => cmd_targetset(rest).map(|()| 0),
        "proportions" => cmd_proportions(rest).map(|()| 0),
        "regions" => cmd_regions(rest).map(|()| 0),
        "conform" => cmd_conform(rest).map(|()| 0),
        "run-target" => cmd_run_target(rest),
        "battery" => cmd_battery(rest).map(|()| 0),
        "facestate" => cmd_facestate(rest).map(|()| 0),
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
