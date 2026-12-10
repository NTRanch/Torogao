#![forbid(unsafe_code)]
//! CLI: `motiongen-importer convert|fk-dump|inspect`.
//!
//! Exit codes: 0 success; 2 usage error; 3 the input was refused
//! (a named MGIN-* refusal on stderr); 4 an I/O error. A refused
//! input never produces an output file.

use motiongen_importer::djson::{Value, to_d_json};
use motiongen_importer::emit::{convert, report_json};
use motiongen_importer::fk::fk_all;
use motiongen_importer::motion::{MotionDoc, parse_motion, verify_manifest};

fn usage() -> String {
    "usage:\n  motiongen-importer convert [--manifest <manifest.json>] [--name <clip-name>] \
     [--hierarchy-out <hierarchy.json>] <input.json> <output.clip.json>\n  \
     motiongen-importer fk-dump <input.json>\n  motiongen-importer inspect <input.json>"
        .to_string()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("convert") => convert_cmd(&args[1..]),
        Some("fk-dump") => fk_dump_cmd(&args[1..]),
        Some("inspect") => inspect_cmd(&args[1..]),
        _ => Err((2, usage())),
    };
    match result {
        Ok(()) => {}
        Err((code, message)) => {
            eprintln!("{message}");
            std::process::exit(i32::from(code));
        }
    }
}

fn read_input(path: &str) -> Result<Vec<u8>, (u8, String)> {
    std::fs::read(path).map_err(|e| (4, format!("cannot read {path}: {e}")))
}

fn decode(path: &str) -> Result<MotionDoc, (u8, String)> {
    let bytes = read_input(path)?;
    parse_motion(&bytes).map_err(|r| (3, format!("REFUSED {r}")))
}

fn default_name(input: &str) -> String {
    let base = input.rsplit(['/', '\\']).next().unwrap_or(input);
    let stem = base.strip_suffix(".json").unwrap_or(base);
    if stem.is_empty() {
        "motiongen-action".to_string()
    } else {
        stem.to_string()
    }
}

fn convert_cmd(args: &[String]) -> Result<(), (u8, String)> {
    let mut manifest: Option<String> = None;
    let mut name: Option<String> = None;
    let mut hierarchy_out: Option<String> = None;
    let mut positional: Vec<&String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--manifest" | "--name" | "--hierarchy-out" => {
                let flag = args[i].clone();
                i += 1;
                let value = args
                    .get(i)
                    .ok_or_else(|| (2, format!("{flag} requires a value")))?;
                match flag.as_str() {
                    "--manifest" => manifest = Some(value.clone()),
                    "--name" => name = Some(value.clone()),
                    _ => hierarchy_out = Some(value.clone()),
                }
                i += 1;
            }
            _ => {
                positional.push(&args[i]);
                i += 1;
            }
        }
    }
    if positional.len() != 2 {
        return Err((2, usage()));
    }
    let (input, output) = (positional[0], positional[1]);
    let bytes = read_input(input)?;
    let doc = parse_motion(&bytes).map_err(|r| (3, format!("REFUSED {r}")))?;

    // Manifest verification happens before any output is written:
    // a file that fails its provenance pin converts to nothing.
    let mut manifest_report: Option<Value> = None;
    if let Some(manifest_path) = &manifest {
        let manifest_bytes = read_input(manifest_path)?;
        let file_name = input.rsplit(['/', '\\']).next().unwrap_or(input);
        let entry = verify_manifest(&manifest_bytes, file_name, &bytes)
            .map_err(|r| (3, format!("REFUSED {r}")))?;
        let cycle = match entry.entry.get("cycle") {
            Some(c @ Value::Arr(_)) => c.clone(),
            _ => Value::Null,
        };
        manifest_report = Some(Value::obj(vec![
            ("entry", Value::Str(entry.id.clone())),
            ("file", Value::Str(file_name.to_string())),
            ("sha256_verified", Value::Bool(true)),
            ("source_cycle_not_applied", cycle),
        ]));
    }

    let clip_name = name.unwrap_or_else(|| default_name(input));
    let conversion = convert(&doc, &clip_name);
    let text = to_d_json(&conversion.clip);
    std::fs::write(output, format!("{text}\n"))
        .map_err(|e| (4, format!("cannot write {output}: {e}")))?;
    if let Some(path) = &hierarchy_out {
        let h = to_d_json(&conversion.report.hierarchy);
        std::fs::write(path, format!("{h}\n"))
            .map_err(|e| (4, format!("cannot write {path}: {e}")))?;
    }
    let mut report = report_json(&conversion.report, &doc);
    if let (Value::Obj(fields), Some(m)) = (&mut report, manifest_report) {
        fields.push(("manifest".to_string(), m));
    }
    println!("{}", to_d_json(&report));
    Ok(())
}

fn fk_dump_cmd(args: &[String]) -> Result<(), (u8, String)> {
    if args.len() != 1 {
        return Err((2, usage()));
    }
    let doc = decode(&args[0])?;
    let positions = fk_all(&doc);
    let frames = Value::Arr(
        positions
            .iter()
            .map(|frame| {
                Value::Arr(
                    frame
                        .iter()
                        .map(|p| Value::Arr(p.iter().map(|v| Value::Float(*v)).collect()))
                        .collect(),
                )
            })
            .collect(),
    );
    let dump = Value::obj(vec![
        (
            "format",
            Value::Str("motiongen-importer/fk-dump/1".to_string()),
        ),
        ("frames", Value::Int(doc.frames() as i64)),
        ("positions", frames),
    ]);
    println!("{}", to_d_json(&dump));
    Ok(())
}

fn inspect_cmd(args: &[String]) -> Result<(), (u8, String)> {
    if args.len() != 1 {
        return Err((2, usage()));
    }
    let doc = decode(&args[0])?;
    println!("schema: {}", motiongen_importer::motion::SCHEMA);
    println!("coordinates: {}", motiongen_importer::motion::COORDINATES);
    println!("fps: {} (rate {}/{})", doc.fps, doc.rate_num, doc.rate_den);
    println!("frames: {}", doc.frames());
    println!("joints: 22 (contract skeleton)");
    println!("source sha256: {}", doc.source_sha256);
    match &doc.provenance {
        Some(Value::Obj(fields)) => {
            println!("provenance: present ({} keys)", fields.len());
        }
        _ => println!("provenance: absent"),
    }
    if !doc.extra_top_level_keys.is_empty() {
        println!(
            "extra top-level keys: {}",
            doc.extra_top_level_keys.join(", ")
        );
    }
    Ok(())
}
