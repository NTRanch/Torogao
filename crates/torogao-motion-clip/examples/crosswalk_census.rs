//! crosswalk_census — the crosswalk conformance checker
//! (corpus-adaptation plan item 4). Censuses the mechanism
//! -> Torogao crosswalk's mapping table, plus any authored
//! beats supplied as JSON, against the registry of landed
//! receivers, and prints the deterministic census report:
//! every reference with no landed receiver is a named drop
//! carrying its mechanism ID.
//!
//! Usage:
//!   crosswalk_census <crosswalk.md> [beats.json]
//!
//! beats.json is a JSON array of objects:
//!   {"source": "...", "mechanism": "mech-..." | null,
//!    "channels": ["mat....", "Fac_..."], "categories": ["TG-..."]}
//!
//! Exit status is 0 when the census reports zero unnamed
//! drops, 1 otherwise. Named drops are visibility, not
//! failure — they are the standing unlanded-receiver gaps
//! (crosswalk section 5), in numbers.

use std::process::ExitCode;

use serde_json::Value;
use torogao_motion_clip::crosswalk::{
    Beat, census_beats, census_crosswalk, current_registry, parse_crosswalk, render_report,
};

fn beat_from_json(value: &Value) -> Beat {
    let strings = |key: &str| -> Vec<String> {
        value
            .get(key)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    Beat {
        source: value
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("beat")
            .to_string(),
        mechanism: value
            .get("mechanism")
            .and_then(Value::as_str)
            .map(str::to_string),
        channels: strings("channels"),
        categories: strings("categories"),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 || args.len() > 3 {
        eprintln!("usage: crosswalk_census <crosswalk.md> [beats.json]");
        return ExitCode::from(2);
    }
    let document = match std::fs::read_to_string(&args[1]) {
        Ok(document) => document,
        Err(error) => {
            eprintln!("cannot read {}: {error}", args[1]);
            return ExitCode::from(2);
        }
    };
    let rows = match parse_crosswalk(&document) {
        Ok(rows) => rows,
        Err(error) => {
            eprintln!("crosswalk parse failed: {error}");
            return ExitCode::from(2);
        }
    };
    let registry = current_registry();
    let mut report = census_crosswalk(&rows, &registry);
    if args.len() == 3 {
        let beats_json = match std::fs::read_to_string(&args[2]) {
            Ok(text) => text,
            Err(error) => {
                eprintln!("cannot read {}: {error}", args[2]);
                return ExitCode::from(2);
            }
        };
        let parsed: Value = match serde_json::from_str(&beats_json) {
            Ok(value) => value,
            Err(error) => {
                eprintln!("beats parse failed: {error}");
                return ExitCode::from(2);
            }
        };
        let beats: Vec<Beat> = parsed
            .as_array()
            .map(|items| items.iter().map(beat_from_json).collect())
            .unwrap_or_default();
        report.absorb(census_beats(&beats, &registry));
    }
    let rendered = render_report(&report);
    print!("{rendered}");
    if report.unnamed_drops() == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
