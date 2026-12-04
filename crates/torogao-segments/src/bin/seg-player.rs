//! `seg-player` CLI — thin shell over the crate API, grammar
//! mirroring cinematic-core's `cine-core`:
//!   seg-player check   <manifest.json>
//!   seg-player freeze  <manifest.json>            -> frozen doc on stdout
//!   seg-player play    <manifest.json> [inputs.json] -> trace doc on stdout
//! Refusals print `SEG-*: message` to stderr and exit 2.

use cinematic_segments::{freeze_document, play, serialize_canonical, validate, PlayInputs};
use serde_json::Value;
use std::collections::BTreeMap;
use std::process::ExitCode;

fn read(path: &str) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("parse {path}: {e}"))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let run = (|| -> Result<String, String> {
        match args.get(1).map(String::as_str) {
            Some("check") => {
                let doc = read(args.get(2).ok_or("usage: check <file>")?)?;
                validate(&doc).map_err(|e| e.to_string())?;
                Ok("ok".to_string())
            }
            Some("freeze") => {
                let doc = read(args.get(2).ok_or("usage: freeze <file>")?)?;
                let frozen = freeze_document(&doc).map_err(|e| e.to_string())?;
                Ok(serialize_canonical(&frozen))
            }
            Some("play") => {
                let doc = read(args.get(2).ok_or("usage: play <file> [inputs]")?)?;
                let mut inputs = PlayInputs::default();
                if let Some(ipath) = args.get(3) {
                    let iv = read(ipath)?;
                    if let Some(loops) = iv.get("loops").and_then(Value::as_object) {
                        let mut map = BTreeMap::new();
                        for (k, v) in loops {
                            map.insert(
                                k.clone(),
                                v.as_u64().ok_or("loops values must be integers")?,
                            );
                        }
                        inputs.loops = map;
                    }
                    inputs.interrupt_at_tick = iv.get("interrupt_at_tick").and_then(Value::as_u64);
                    inputs.max_ticks = iv.get("max_ticks").and_then(Value::as_u64);
                }
                let trace = play(&doc, &inputs).map_err(|e| e.to_string())?;
                Ok(trace.to_canonical_string())
            }
            _ => Err("usage: seg-player <check|freeze|play> <manifest.json> [inputs.json]".into()),
        }
    })();
    match run {
        Ok(out) => {
            println!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}
