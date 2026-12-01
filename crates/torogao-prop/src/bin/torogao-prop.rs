//! The `torogao-prop` CLI — G-P1's code surface (G-P0 DESIGN
//! section 4.7): `validate`, `freeze`, `sheet`, `resolve`,
//! `bind`, `place`, `trace`, `enrol`, `census`, `level-load`
//! over the prop formats. Deterministic: the same inputs
//! produce byte-identical output. Refusals print as
//! `{"error":{"code","message"}}` on stderr with exit code 2.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::Value;
use torogao_prop::canon::{canonical_string, freeze_hex, parse_document};
use torogao_prop::catalogue::{self, Provenance};
use torogao_prop::level;
use torogao_prop::refusal::{R, Refusal};
use torogao_prop::resolve::{resolve_grips, resolve_template};
use torogao_prop::scene::{place_prop, trace_hash};
use torogao_prop::sheet::render_sheet;
use torogao_prop::validate::validate_document;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(output) => {
            println!("{output}");
            ExitCode::SUCCESS
        }
        Err(refusal) => {
            eprintln!(
                "{}",
                canonical_string(&serde_json::json!({
                    "error": {"code": refusal.code, "message": refusal.message}
                }))
            );
            ExitCode::from(2)
        }
    }
}

fn run(args: &[String]) -> R<String> {
    let (verb, rest) = args
        .split_first()
        .ok_or_else(|| Refusal::new("USAGE", usage()))?;
    match verb.as_str() {
        "validate" => {
            let doc = read_doc(&one_path(rest, "validate <file>")?)?;
            validate_document(&doc)?;
            Ok(ok(&[
                ("valid", Value::Bool(true)),
                ("freeze", str_val(&freeze_hex(&doc))),
            ]))
        }
        "freeze" => {
            let doc = read_doc(&one_path(rest, "freeze <file>")?)?;
            Ok(ok(&[("freeze", str_val(&freeze_hex(&doc)))]))
        }
        "sheet" => {
            let doc = read_doc(&one_path(rest, "sheet <file>")?)?;
            render_sheet(&doc)
        }
        "resolve" => cmd_resolve(rest),
        "bind" => cmd_bind(rest),
        "place" => cmd_place(rest),
        "trace" => cmd_trace(rest),
        "enrol" => cmd_enrol(rest),
        "census" => {
            let catalogue_path = flag_path(rest, "--catalogue", "census --catalogue <path>")?;
            let cat = catalogue::load(&catalogue_path)?;
            let count = cat.census()?;
            Ok(ok(&[("entries", int_val(count as u64))]))
        }
        "level-load" => cmd_level_load(rest),
        _ => Err(Refusal::new("USAGE", usage())),
    }
}

/// `resolve <template> <body-parameters> <out>`: resolves a
/// template to a record file (canonical bytes).
fn cmd_resolve(rest: &[String]) -> R<String> {
    if rest.len() != 3 {
        return Err(Refusal::new(
            "USAGE",
            "resolve <template> <body-parameters> <out>",
        ));
    }
    let template = read_doc(Path::new(&rest[0]))?;
    let body = read_doc(Path::new(&rest[1]))?;
    let record = resolve_template(&template, &body)?;
    std::fs::write(&rest[2], canonical_string(&record))
        .map_err(|e| Refusal::new("PRP-INPUT", format!("cannot write {}: {e}", rest[2])))?;
    Ok(ok(&[
        (
            "resolved",
            str_val(record.get("id").and_then(Value::as_str).unwrap_or("")),
        ),
        ("freeze", str_val(&freeze_hex(&record))),
        ("out", str_val(&rest[2])),
    ]))
}

/// `bind <record> <puppet> [body-parameters]`: resolves a
/// record's grips against a puppet's anchors.
fn cmd_bind(rest: &[String]) -> R<String> {
    if rest.len() < 2 || rest.len() > 3 {
        return Err(Refusal::new(
            "USAGE",
            "bind <record> <puppet> [body-parameters]",
        ));
    }
    let record = read_doc(Path::new(&rest[0]))?;
    let puppet = read_doc(Path::new(&rest[1]))?;
    let body = match rest.get(2) {
        Some(path) => Some(read_doc(Path::new(path))?),
        None => None,
    };
    let binding = resolve_grips(&record, &puppet, body.as_ref())?;
    let binds: Vec<Value> = binding
        .binds
        .iter()
        .map(|b| {
            serde_json::json!({
                "role": b.role, "hand": b.hand, "anchor": b.anchor,
            })
        })
        .collect();
    Ok(ok(&[
        ("record", str_val(&binding.record_id)),
        ("binds", Value::Array(binds)),
    ]))
}

/// `place <record> <placement-id> [--puppet <file>]
/// [--body <file>] [--channels a,b]`: places a prop as a
/// scene citizen (hand surface (b)'s consume-side operation).
fn cmd_place(rest: &[String]) -> R<String> {
    let inputs = place_inputs(rest)?;
    let grip = match &inputs.puppet {
        Some(puppet) => Some(resolve_grips(&inputs.record, puppet, inputs.body.as_ref())?),
        None => None,
    };
    let channel_refs: Vec<&str> = inputs.channels.iter().map(String::as_str).collect();
    let placed = place_prop(
        &inputs.record,
        &inputs.placement_id,
        grip.as_ref(),
        &channel_refs,
    )?;
    Ok(ok(&[
        ("placement_id", str_val(&placed.placement_id)),
        ("record", str_val(&placed.record_id)),
        ("freeze", str_val(&placed.record_freeze)),
        ("grip_state", str_val(&format!("{:?}", placed.grip_state))),
        ("sway_active", Value::Bool(placed.sway.is_some())),
    ]))
}

/// `trace <record> <frames> [--puppet <file>] [--body <file>]
/// [--channels a,b]`: prints the sway trace hash of a placed
/// prop over the given frame count.
fn cmd_trace(rest: &[String]) -> R<String> {
    if rest.len() < 2 {
        return Err(Refusal::new("USAGE", "trace <record> <frames> [flags]"));
    }
    let record = read_doc(Path::new(&rest[0]))?;
    let frames: u64 = rest[1].parse().map_err(|_| {
        Refusal::new(
            "USAGE",
            "trace <record> <frames> [flags]: frames must be an integer",
        )
    })?;
    let (puppet, body, channels) = parse_place_flags(&rest[2..], "trace")?;
    let grip = match &puppet {
        Some(puppet) => Some(resolve_grips(&record, puppet, body.as_ref())?),
        None => None,
    };
    let channel_refs: Vec<&str> = channels.iter().map(String::as_str).collect();
    let placed = place_prop(&record, "trace", grip.as_ref(), &channel_refs)?;
    let hash = trace_hash(&[placed], frames)?;
    Ok(ok(&[
        ("trace_freeze", str_val(&hash)),
        ("frames", int_val(frames)),
    ]))
}

/// Parses the `[--puppet <file>] [--body <file>]
/// [--channels a,b]` flag tail shared by `place` and `trace`.
fn parse_place_flags(
    flags: &[String],
    verb: &str,
) -> R<(Option<Value>, Option<Value>, Vec<String>)> {
    let mut puppet = None;
    let mut body = None;
    let mut channels: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < flags.len() {
        match flags[i].as_str() {
            "--puppet" => {
                puppet = Some(read_doc(Path::new(
                    flags.get(i + 1).ok_or_else(usage_err)?,
                ))?);
                i += 2;
            }
            "--body" => {
                body = Some(read_doc(Path::new(
                    flags.get(i + 1).ok_or_else(usage_err)?,
                ))?);
                i += 2;
            }
            "--channels" => {
                let list = flags.get(i + 1).ok_or_else(usage_err)?;
                channels = list.split(',').map(str::to_string).collect();
                i += 2;
            }
            other => {
                return Err(Refusal::new(
                    "USAGE",
                    format!("{verb}: unknown flag `{other}`"),
                ));
            }
        }
    }
    Ok((puppet, body, channels))
}

/// `enrol <record> --catalogue <path> --label <label>
/// --source-workflow <s> --record <r> --date <d>`.
fn cmd_enrol(rest: &[String]) -> R<String> {
    let record_path = one_path(rest, "enrol <record> [flags]")?;
    let catalogue_path = flag_path(rest, "--catalogue", "enrol ... --catalogue <path>")?;
    let label = flag(rest, "--label")?;
    let provenance = Provenance {
        source_workflow: flag(rest, "--source-workflow")?,
        record: flag(rest, "--record")?,
        date: flag(rest, "--date")?,
    };
    let freeze = catalogue::enrol(&catalogue_path, &record_path, &label, &provenance)?;
    Ok(ok(&[("enrolled_freeze", str_val(&freeze))]))
}

/// `level-load <level> --catalogue <path>
/// [--puppet <wielder>=<file>]... [--body <file>]`.
fn cmd_level_load(rest: &[String]) -> R<String> {
    let level_path = one_path(rest, "level-load <level> [flags]")?;
    let catalogue_path = flag_path(rest, "--catalogue", "level-load ... --catalogue <path>")?;
    let level_doc = read_doc(&level_path)?;
    let cat = catalogue::load(&catalogue_path)?;
    let mut puppets: BTreeMap<String, Value> = BTreeMap::new();
    let mut body: Option<Value> = None;
    let mut i = 1usize;
    while i < rest.len() {
        match rest[i].as_str() {
            "--puppet" => {
                let spec = rest.get(i + 1).ok_or_else(usage_err)?;
                let (wielder, file) = spec
                    .split_once('=')
                    .ok_or_else(|| Refusal::new("USAGE", "--puppet <wielder>=<file>"))?;
                puppets.insert(wielder.to_string(), read_doc(Path::new(file))?);
                i += 2;
            }
            "--body" => {
                body = Some(read_doc(Path::new(rest.get(i + 1).ok_or_else(usage_err)?))?);
                i += 2;
            }
            "--catalogue" => {
                i += 2;
            }
            other => {
                return Err(Refusal::new(
                    "USAGE",
                    format!("level-load: unknown flag `{other}`"),
                ));
            }
        }
    }
    let citizens = level::load_level_props(&level_doc, &cat, &puppets, body.as_ref())?;
    let placed: Vec<Value> = citizens
        .iter()
        .map(|c| {
            serde_json::json!({
                "placement_id": c.placement_id,
                "record": c.record_id,
                "freeze": c.record_freeze,
                "grip_state": format!("{:?}", c.grip_state),
            })
        })
        .collect();
    Ok(ok(&[("placed", Value::Array(placed))]))
}

/// The parsed inputs of the `place` verb.
struct PlaceInputs {
    record: Value,
    placement_id: String,
    puppet: Option<Value>,
    body: Option<Value>,
    channels: Vec<String>,
}

fn place_inputs(rest: &[String]) -> R<PlaceInputs> {
    if rest.len() < 2 {
        return Err(Refusal::new(
            "USAGE",
            "place <record> <placement-id> [--puppet <file>] [--body <file>] [--channels a,b]",
        ));
    }
    let record = read_doc(Path::new(&rest[0]))?;
    let placement_id = rest[1].clone();
    let (puppet, body, channels) = parse_place_flags(&rest[2..], "place")?;
    Ok(PlaceInputs {
        record,
        placement_id,
        puppet,
        body,
        channels,
    })
}

fn read_doc(path: &Path) -> R<Value> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| Refusal::new("PRP-INPUT", format!("{}: cannot read: {e}", path.display())))?;
    parse_document(&text)
}

fn one_path(rest: &[String], usage: &str) -> R<PathBuf> {
    rest.first()
        .map(PathBuf::from)
        .ok_or_else(|| Refusal::new("USAGE", usage.to_string()))
}

fn flag(rest: &[String], name: &str) -> R<String> {
    let pos = rest
        .iter()
        .position(|a| a == name)
        .ok_or_else(|| Refusal::new("USAGE", format!("missing flag {name} <value>")))?;
    rest.get(pos + 1)
        .cloned()
        .ok_or_else(|| Refusal::new("USAGE", format!("flag {name} needs a value")))
}

fn flag_path(rest: &[String], name: &str, usage: &str) -> R<PathBuf> {
    flag(rest, name).map(PathBuf::from).map_err(|e| {
        if e.code == "USAGE" {
            Refusal::new("USAGE", usage.to_string())
        } else {
            e
        }
    })
}

fn usage_err() -> Refusal {
    Refusal::new("USAGE", usage())
}

fn ok(fields: &[(&str, Value)]) -> String {
    let mut map = serde_json::Map::new();
    map.insert("ok".to_string(), Value::Bool(true));
    for (key, value) in fields {
        map.insert(key.to_string(), value.clone());
    }
    canonical_string(&Value::Object(map))
}

fn str_val(s: &str) -> Value {
    Value::String(s.to_string())
}

/// An integer JSON value (counts and frame numbers are
/// integers in the CLI's output, not floats).
fn int_val(n: u64) -> Value {
    Value::Number(n.into())
}

fn usage() -> String {
    "torogao-prop <verb>:\n  validate <file>\n  freeze <file>\n  sheet <file>\n  \
     resolve <template> <body-parameters> <out>\n  bind <record> <puppet> [body-parameters]\n  \
     place <record> <placement-id> [--puppet <file>] [--body <file>] [--channels a,b]\n  \
     trace <record> <frames> [--puppet <file>] [--body <file>] [--channels a,b]\n  \
     enrol <record> --catalogue <path> --label <label> --source-workflow <s> --record <r> --date <d>\n  \
     census --catalogue <path>\n  \
     level-load <level> --catalogue <path> [--puppet <wielder>=<file>] [--body <file>]"
        .to_string()
}
