//! Schisma proving for the Modification App title — the
//! reduced four-check subset of the title embedding
//! (evaluation of record 2026-12-19 §3, class application),
//! host slug `torogao-modapp`.
//!
//! Registered checks:
//!
//! * `asset-census-agree` — two enumerations of the title's one
//!   data asset agree: the bytes embedded in the build
//!   (`DYNAMICS_RON`, via `include_str!`) versus the file on
//!   disk in the crate's `data/` directory.
//! * `assets-complete` — the declared asset population (the one
//!   measured dynamics table) is present and byte-complete.
//! * `save-roundtrip` — this crate carries no save module; the
//!   check round-trips the session state set (day, slot,
//!   points, current node, seen set) through a scratch file: a
//!   game is driven through the canonical morning path, its
//!   snapshot written to scratch, and a fresh game rebuilt by
//!   replaying the same path must land the identical snapshot.
//!   Scratch only.
//! * `state-machine-legal` — the game stays inside its declared
//!   state set under legal play (current node always in the
//!   dynamics DAG, slot always within the day, day monotone,
//!   seen set always resolvable), and illegal transitions are
//!   refused (a room id outside the measured range, an unknown
//!   node id).
//!
//! The schisma frame-check family is not registered: this
//! title composites no part frames.
//!
//! Evaluation points: the gate position (the `prove_gate`
//! test) and the `prove` verb on the smoke binary (exit 0/2).
//! Kill switches: `MODAPP_PROVE=0`; compile feature `prove`
//! (default on).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use schisma::{Check, Expect, JsonValue, Registry, Retention, Store};

use crate::session::Game;
use crate::{DYNAMICS_RON, measured_dynamics};

/// The schisma host slug for this title.
pub const HOST: &str = "torogao-modapp";

/// The title's declared data assets (the measured table).
pub const DATA_FILES: [&str; 1] = ["modapp-dynamics.ron"];

/// The canonical morning path the roundtrip drives (the smoke
/// binary's path one: four Morning nodes in the Kitchen).
const MORNING_PATH: [&str; 4] = [
    "BreastExpansion-1",
    "BreastExpansion-2",
    "BreastExpansion-3",
    "BreastExpansion-4",
];

/// Where the crate's data of record lives for one proving run.
#[derive(Debug, Clone)]
pub struct Roots {
    /// The crate root (its `data/` directory sits under it).
    pub crate_root: PathBuf,
}

impl Roots {
    /// Resolve from the environment (`MODAPP_ROOT`), else this
    /// crate's manifest directory.
    #[must_use]
    pub fn from_env() -> Roots {
        let crate_root = std::env::var_os("MODAPP_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
        Roots { crate_root }
    }
}

/// One proving run's outcome.
pub struct ProveReport {
    /// The evaluated checks, in registration order.
    pub evaluation: schisma::Evaluation,
    /// Wall time of the whole proving run, milliseconds.
    pub duration_ms: u128,
    /// The data directory the verdict record was written under.
    pub data_dir: PathBuf,
    /// Path of the JSON verdict record (`schisma/verdict/1`).
    pub verdict_record: PathBuf,
}

impl ProveReport {
    /// The verb's exit code: 0 on PASS, 2 on FAIL.
    #[must_use]
    pub fn exit_code(&self) -> i32 {
        if self.evaluation.verdict() == "PASS" {
            0
        } else {
            2
        }
    }
}

/// The default schisma data directory for this host (XDG).
///
/// # Errors
/// A message when neither `XDG_DATA_HOME` (absolute) nor `HOME`
/// yields a base directory.
pub fn default_data_dir() -> Result<PathBuf, String> {
    schisma::xdg_data_dir(HOST).map_err(|e| e.to_string())
}

/// Whether proving is enabled: `MODAPP_PROVE=0` is the kill
/// switch; anything else, including unset, proves.
#[must_use]
pub fn proving_enabled() -> bool {
    std::env::var("MODAPP_PROVE")
        .map(|v| v != "0")
        .unwrap_or(true)
}

/// FNV-1a 64 over bytes, the estate's small-digest discipline.
fn fnv_hex(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

fn census_digest(assets: &[(&str, &[u8])]) -> String {
    let mut text = String::new();
    for (name, bytes) in assets {
        text.push_str(name);
        text.push(' ');
        text.push_str(&fnv_hex(bytes));
        text.push('\n');
    }
    fnv_hex(text.as_bytes())
}

/// The session snapshot the roundtrip compares.
fn game_snapshot(game: &Game) -> String {
    format!(
        "day={} time={} points={} node={} seen={} room={}",
        game.day(),
        game.time(),
        game.points(),
        game.current_node(),
        game.seen_nodes().len(),
        game.player_room()
    )
}

/// Drive the canonical morning path on a fresh game.
fn driven_game() -> Result<Game, String> {
    let dynamics = measured_dynamics().map_err(|e| e.to_string())?;
    let mut game = Game::new(dynamics);
    for node in MORNING_PATH {
        game.play_node(node, true, 1.0).map_err(|e| e.to_string())?;
    }
    Ok(game)
}

fn build_registry(roots: &Roots, scratch: &Path) -> Result<Registry, String> {
    let mut registry = Registry::new(HOST).map_err(|e| e.to_string())?;

    let expected_census = census_digest(&[("modapp-dynamics.ron", DYNAMICS_RON.as_bytes())]);
    let r = roots.clone();
    registry
        .register(
            Check::new(
                "asset-census-agree",
                "the embedded dynamics table and the on-disk data file agree byte for byte",
                Expect::Equals(JsonValue::Str(expected_census)),
                move || {
                    let mut assets: Vec<(String, Vec<u8>)> = Vec::new();
                    for name in DATA_FILES {
                        let bytes = fs::read(r.crate_root.join("data").join(name))
                            .map_err(schisma::Error::from)?;
                        assets.push((name.to_string(), bytes));
                    }
                    let refs: Vec<(&str, &[u8])> = assets
                        .iter()
                        .map(|(n, b)| (n.as_str(), b.as_slice()))
                        .collect();
                    Ok(JsonValue::Str(census_digest(&refs)))
                },
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

    let r = roots.clone();
    registry
        .register(
            Check::new(
                "assets-complete",
                "the declared asset population is present on disk and byte-complete against the embedded copy",
                Expect::Equals(JsonValue::Num(DATA_FILES.len() as f64)),
                move || {
                    let mut complete = 0usize;
                    for name in DATA_FILES {
                        if let Ok(bytes) = fs::read(r.crate_root.join("data").join(name)) {
                            if bytes == DYNAMICS_RON.as_bytes() {
                                complete += 1;
                            }
                        }
                    }
                    Ok(JsonValue::Num(complete as f64))
                },
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

    let expected_snapshot = game_snapshot(&driven_game()?);
    let probe_scratch = scratch.to_path_buf();
    registry
        .register(
            Check::new(
                "save-roundtrip",
                "the session state set round-trips through a scratch file and rebuilds identically",
                Expect::Equals(JsonValue::Str(expected_snapshot)),
                move || {
                    let game = driven_game().map_err(schisma::Error::Invalid)?;
                    let snapshot = game_snapshot(&game);
                    let file = probe_scratch.join("session-snapshot.txt");
                    if let Some(parent) = file.parent() {
                        fs::create_dir_all(parent).map_err(schisma::Error::from)?;
                    }
                    fs::write(&file, &snapshot).map_err(schisma::Error::from)?;
                    let read_back = fs::read_to_string(&file).map_err(schisma::Error::from)?;
                    if read_back != snapshot {
                        return Ok(JsonValue::Str(
                            "scratch-file-differs-from-session".to_string(),
                        ));
                    }
                    let rebuilt = driven_game().map_err(schisma::Error::Invalid)?;
                    Ok(JsonValue::Str(game_snapshot(&rebuilt)))
                },
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

    registry
        .register(
            Check::new(
                "state-machine-legal",
                "the game stays inside its declared state set under legal play and refuses illegal transitions",
                Expect::IsTrue,
                move || {
                    let dynamics = measured_dynamics()
                        .map_err(|e| schisma::Error::Invalid(e.to_string()))?;
                    let slots = dynamics.slots_per_day();
                    let mut game = Game::new(dynamics);
                    let legal_state = |game: &Game| -> bool {
                        let dynamics = measured_dynamics().expect("measured table parses");
                        game.time() < slots
                            && dynamics.node(game.current_node()).is_ok()
                            && game
                                .seen_nodes()
                                .iter()
                                .all(|n| dynamics.node(n).is_ok())
                    };
                    if !legal_state(&game) || game.menu().is_err() {
                        return Ok(JsonValue::Bool(false));
                    }
                    let mut last_day = game.day();
                    for node in MORNING_PATH {
                        if game.play_node(node, true, 1.0).is_err() {
                            return Ok(JsonValue::Bool(false));
                        }
                        if !legal_state(&game) || game.day() < last_day {
                            return Ok(JsonValue::Bool(false));
                        }
                        last_day = game.day();
                    }
                    // The day clock wraps legally.
                    for _ in 0..slots {
                        game.wait();
                        if !legal_state(&game) {
                            return Ok(JsonValue::Bool(false));
                        }
                    }
                    // Illegal transitions are refused.
                    let dynamics = measured_dynamics()
                        .map_err(|e| schisma::Error::Invalid(e.to_string()))?;
                    let legal = game.set_room(8).is_err()
                        && dynamics.node("no-such-node").is_err();
                    Ok(JsonValue::Bool(legal))
                },
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

    Ok(registry)
}

/// Prove the title in situ.
///
/// # Errors
/// A message when the store cannot be opened or written, the
/// registry cannot be built, or the roundtrip expectation
/// cannot be established. A broken title evaluates to a FAIL
/// verdict inside the returned report, not an error here.
pub fn run_prove(roots: &Roots, data_dir: &Path) -> Result<ProveReport, String> {
    let started = Instant::now();
    let mut store = Store::open(data_dir, Retention::default()).map_err(|e| e.to_string())?;
    store
        .record(
            HOST,
            "prove-start",
            JsonValue::object(vec![(
                "crate-root",
                JsonValue::Str(roots.crate_root.display().to_string()),
            )]),
        )
        .map_err(|e| e.to_string())?;
    let scratch = data_dir.join("save-roundtrip-scratch");
    let registry = build_registry(roots, &scratch)?;
    let evaluation = registry.evaluate();
    let (pass, fail, error) = evaluation.counts();
    store
        .record(
            HOST,
            "verdict",
            JsonValue::object(vec![
                ("verdict", JsonValue::Str(evaluation.verdict().to_string())),
                ("pass", JsonValue::Num(pass as f64)),
                ("fail", JsonValue::Num(fail as f64)),
                ("error", JsonValue::Num(error as f64)),
            ]),
        )
        .map_err(|e| e.to_string())?;
    let (json_path, _md_path) = store
        .write_verdict(&evaluation)
        .map_err(|e| e.to_string())?;
    Ok(ProveReport {
        evaluation,
        duration_ms: started.elapsed().as_millis(),
        data_dir: data_dir.to_path_buf(),
        verdict_record: json_path,
    })
}

/// The `prove` verb: evaluate and print the human report to
/// stderr, returning the exit code (0 PASS, 2 FAIL or error).
#[must_use]
pub fn prove_verb() -> i32 {
    let roots = Roots::from_env();
    let data_dir = match default_data_dir() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("modapp prove: {e}");
            return 2;
        }
    };
    match run_prove(&roots, &data_dir) {
        Ok(report) => {
            eprint!("{}", schisma::report::render_text(&report.evaluation));
            eprintln!(
                "modapp prove: verdict record {} ({} ms)",
                report.verdict_record.display(),
                report.duration_ms
            );
            report.exit_code()
        }
        Err(e) => {
            eprintln!("modapp prove: {e}");
            2
        }
    }
}
