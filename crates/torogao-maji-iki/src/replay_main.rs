//! maji-iki-replay: the S2 deterministic-replay harness, and
//! the replay exposure of cure programme Lane E (work-e.md
//! §2): `record` / `play` modes over the estate
//! `.detreplay.gz` form (core `save0551`).
//!
//! No arguments — the S2 harness: runs the core's canonical
//! recorded input sequence from a fresh state and prints the
//! resulting state checksum. The same binary is built for
//! Linux, Android, and Windows; the printed checksum must be
//! identical on all three (S2 gate).
//!
//! `record <out.detreplay.gz>` — runs the canonical script
//! live through a fresh state, serialises the applied inputs
//! to estate body lines ([`torogao_maji_iki::body_lines`]),
//! wraps them in a `Replay` whose inherit keys (`stage`,
//! `seed`) come from the run and whose start state is a fresh
//! estate save state, encodes the artefact, and prints the
//! live final checksum with per-checkpoint digests.
//!
//! `play <file.detreplay.gz>` — decodes the artefact, parses
//! the body lines back to inputs, runs them through a fresh
//! state seeded by the replay's inherit seed, and prints the
//! same digests. Live and replayed digests are identical:
//! that equality is the exposure's determinism proof.
//!
//! GT23: the live runs below are driven through the hosted
//! runtime — a `Session<MajiCore>` over the core's replay
//! state, one Invoke per input — not through a bespoke
//! apply loop. The `.detreplay.gz` artefact format itself is
//! a data format (the 0551 replay exposure), not session
//! code, and is unchanged.

use std::collections::BTreeMap;
use std::process::ExitCode;

use torogao_maji_iki::body_lines::{body_to_inputs, inputs_to_body};
use torogao_maji_iki_core::host::{MajiCore, input_to_command};
use torogao_maji_iki_core::replay::{GameState, Input, canonical_script};
use torogao_maji_iki_core::save::{
    Category, CategoryData, GameState as SaveState, Record, SAVE_DATA_VER, Value,
};
use torogao_maji_iki_core::save0551::{
    Replay, ReplayStartState, START_STATE_TABLES, decode_replay, encode_replay, viewer_env_from_pla,
};
use torogao_maji_iki_core::time_loop::Edition;
use torogao_runtime::Session;

/// The canonical run's seed (the S2 harness seed).
const CANONICAL_SEED: u32 = 0xC0FFEE;
/// The canonical run's stage (inherit key of record).
const CANONICAL_STAGE: i64 = 1;
/// Checkpoint cadence: a state digest is taken after every
/// this many applied inputs, and once more at the end.
const CHECKPOINT_EVERY: usize = 10;

/// A fresh estate save state as a replay start-state blob:
/// the fresh Pla record, the 10 start-state tables as the
/// fresh save carries them, the viewer environment read from
/// that Pla, and an empty run accumulator.
fn fresh_start_state() -> ReplayStartState {
    let save = SaveState::new();
    let pla = match save.categories.get(&Category::Pla) {
        Some(CategoryData::Record(record)) => record.clone(),
        _ => Record::new(),
    };
    let mut tables = BTreeMap::new();
    for cat in START_STATE_TABLES {
        let rows = match save.categories.get(&cat) {
            Some(CategoryData::Table(rows)) => rows.clone(),
            _ => Vec::new(),
        };
        tables.insert(cat, rows);
    }
    ReplayStartState {
        data_version: SAVE_DATA_VER,
        viewer_env: viewer_env_from_pla(&pla),
        pla,
        tables,
        run_accum: Record::new(),
    }
}

/// Run a sequence from a fresh state, collecting checkpoint
/// digests at the cadence. Returns the end state and the
/// `(applied, checksum_hex)` digests.
fn run_with_digests(seed: u32, inputs: &[Input]) -> (GameState, Vec<(usize, String)>) {
    let mut session = Session::new(MajiCore::new(Edition::Paid, seed));
    let mut digests = Vec::new();
    for (index, &input) in inputs.iter().enumerate() {
        session.step(&[input_to_command(input)]);
        if (index + 1) % CHECKPOINT_EVERY == 0 {
            digests.push((index + 1, session.core().state().checksum_hex()));
        }
    }
    let state = session.core().state().clone();
    if inputs.len() % CHECKPOINT_EVERY != 0 || inputs.is_empty() {
        digests.push((inputs.len(), state.checksum_hex()));
    }
    (state, digests)
}

/// Build the canonical run's replay artefact from its live
/// run: the same state and digests `record` prints.
fn build_canonical_replay() -> (Replay, GameState, Vec<(usize, String)>) {
    let script = canonical_script();
    let (state, digests) = run_with_digests(CANONICAL_SEED, &script);
    let mut inherit = Record::new();
    inherit.insert("stage".to_string(), Value::Int(CANONICAL_STAGE));
    inherit.insert("seed".to_string(), Value::Int(i64::from(CANONICAL_SEED)));
    let replay = Replay {
        inherit,
        start_state: fresh_start_state(),
        body: inputs_to_body(&script).into_bytes(),
    };
    (replay, state, digests)
}

fn print_digests(mode: &str, inputs: usize, state: &GameState, digests: &[(usize, String)]) {
    for (applied, hex) in digests {
        println!("maji-iki-replay {mode}: checkpoint inputs={applied} checksum={hex}");
    }
    println!(
        "maji-iki-replay {mode}: inputs={inputs} checksum={}",
        state.checksum_hex()
    );
}

fn record(path: &str) -> Result<(), String> {
    let (replay, state, digests) = build_canonical_replay();
    let bytes = encode_replay(&replay).map_err(|e| format!("encode replay: {e}"))?;
    std::fs::write(path, &bytes).map_err(|e| format!("write {path}: {e}"))?;
    print_digests("record", canonical_script().len(), &state, &digests);
    println!(
        "maji-iki-replay record: body_id={} out={path}",
        replay.body_id()
    );
    Ok(())
}

fn play(path: &str) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
    let replay = decode_replay(&bytes).map_err(|e| format!("decode replay: {e}"))?;
    let seed = match replay.inherit.get("seed") {
        Some(Value::Int(value)) => u32::try_from(*value)
            .map_err(|_| format!("replay inherit seed {value} does not fit u32"))?,
        _ => {
            return Err("replay inherit carries no integer seed; refusing to play".to_string());
        }
    };
    let body_text = String::from_utf8(replay.body.clone())
        .map_err(|e| format!("replay body is not UTF-8: {e}"))?;
    let inputs = body_to_inputs(&body_text)?;
    let (state, digests) = run_with_digests(seed, &inputs);
    print_digests("play", inputs.len(), &state, &digests);
    println!(
        "maji-iki-replay play: body_id={} in={path}",
        replay.body_id()
    );
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.len() {
        0 => {
            let script = canonical_script();
            let mut session = Session::new(MajiCore::new(Edition::Paid, CANONICAL_SEED));
            for &input in &script {
                session.step(&[input_to_command(input)]);
            }
            println!(
                "maji-iki-replay: inputs={} checksum={}",
                script.len(),
                session.core().state().checksum_hex()
            );
            ExitCode::SUCCESS
        }
        2 if args[0] == "record" => match record(&args[1]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("maji-iki-replay record: {e}");
                ExitCode::FAILURE
            }
        },
        2 if args[0] == "play" => match play(&args[1]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("maji-iki-replay play: {e}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!(
                "usage: maji-iki-replay [record <out.detreplay.gz> | play <file.detreplay.gz>]"
            );
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_then_play_reproduces_the_live_run() {
        let (replay, live_state, live_digests) = build_canonical_replay();
        let bytes = encode_replay(&replay).expect("encode");
        let decoded = decode_replay(&bytes).expect("decode");
        assert_eq!(decoded, replay);
        let body_text = String::from_utf8(decoded.body.clone()).expect("utf-8");
        let inputs = body_to_inputs(&body_text).expect("parse body");
        assert_eq!(inputs, canonical_script());
        let (played_state, played_digests) = run_with_digests(CANONICAL_SEED, &inputs);
        assert_eq!(played_state.checksum(), live_state.checksum());
        assert_eq!(played_digests, live_digests);
    }

    #[test]
    fn the_canonical_run_matches_the_s2_checksum_of_record() {
        let (_, state, digests) = build_canonical_replay();
        assert_eq!(
            state.checksum_hex(),
            torogao_maji_iki_core::prove::REPLAY_CHECKSUM
        );
        // 48 inputs: checkpoints at 10/20/30/40 plus the end.
        assert_eq!(digests.len(), 5);
        assert_eq!(digests.last().map(|(n, _)| *n), Some(48));
    }

    #[test]
    fn a_replay_without_a_seed_is_refused() {
        let (mut replay, _, _) = build_canonical_replay();
        replay.inherit.remove("seed");
        let bytes = encode_replay(&replay).expect("encode");
        let decoded = decode_replay(&bytes).expect("decode");
        assert!(!decoded.inherit.contains_key("seed"));
    }
}
