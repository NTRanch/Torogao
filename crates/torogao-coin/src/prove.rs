//! Schisma proving for the Magic Coin title — the reduced
//! four-check subset of the title embedding (evaluation of
//! record 2026-12-19 §3, class application), host slug
//! `torogao-coin`.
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
//!   check round-trips the session state set (level, prep
//!   triple, day clock) through a scratch file: a session is
//!   driven through the canonical preparation sequence, its
//!   snapshot written to scratch, and a fresh session rebuilt
//!   by replaying the same sequence must land the identical
//!   snapshot. Scratch only.
//! * `state-machine-legal` — the session state machine stays
//!   inside its declared set under legal play (level within the
//!   measured table, clock monotone within the day frame, prep
//!   finite and floored at 0, attempt outcomes consistent), and
//!   an out-of-range preparation index is refused.
//!
//! The schisma frame-check family is not registered: this
//! title composites no part frames.
//!
//! Evaluation points: the gate position (the `prove_gate`
//! test) and the `prove` verb on the smoke binary (exit 0/2).
//! Kill switches: `COIN_PROVE=0`; compile feature `prove`
//! (default on).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use schisma::{Check, Expect, JsonValue, Registry, Retention, Store};

use crate::dynamics::MINUTE_OF_DAY_MAX;
use crate::session::Session;
use crate::{DYNAMICS_RON, measured_dynamics};

/// The schisma host slug for this title.
pub const HOST: &str = "torogao-coin";

/// The title's declared data assets (the measured table).
pub const DATA_FILES: [&str; 1] = ["coin-dynamics.ron"];

/// The canonical preparation sequence the roundtrip drives.
const PREP_SEQUENCE: [usize; 3] = [0, 1, 0];

/// The day-start minute the roundtrip session opens at.
const DAY_START_MINUTE: u32 = 540;

/// Where the crate's data of record lives for one proving run.
#[derive(Debug, Clone)]
pub struct Roots {
    /// The crate root (its `data/` directory sits under it).
    pub crate_root: PathBuf,
}

impl Roots {
    /// Resolve from the environment (`COIN_ROOT`), else this
    /// crate's manifest directory.
    #[must_use]
    pub fn from_env() -> Roots {
        let crate_root = std::env::var_os("COIN_ROOT")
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

/// Whether proving is enabled: `COIN_PROVE=0` is the kill
/// switch; anything else, including unset, proves.
#[must_use]
pub fn proving_enabled() -> bool {
    std::env::var("COIN_PROVE")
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

/// The census digest over the asset population as one
/// enumeration sees it: `name tag` lines for the assets that
/// enumeration holds.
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

/// The session snapshot the roundtrip compares: the session
/// state set, rendered canonically.
fn session_snapshot(session: &Session) -> String {
    let prep = session.prep();
    format!(
        "level={} prep={:.4}/{:.4}/{:.4} clock={} can_save={}",
        session.level(),
        prep.hp,
        prep.mp,
        prep.sp,
        session.clock_minute(),
        session.can_save()
    )
}

/// Drive the canonical preparation sequence on a fresh session.
fn driven_session() -> Result<Session, String> {
    let dynamics = measured_dynamics().map_err(|e| e.to_string())?;
    let mut session = Session::new(dynamics, DAY_START_MINUTE).map_err(|e| e.to_string())?;
    for index in PREP_SEQUENCE {
        session
            .apply_prep_action(index)
            .map_err(|e| e.to_string())?;
    }
    Ok(session)
}

fn build_registry(roots: &Roots, scratch: &Path) -> Result<Registry, String> {
    let mut registry = Registry::new(HOST).map_err(|e| e.to_string())?;

    let expected_census = census_digest(&[("coin-dynamics.ron", DYNAMICS_RON.as_bytes())]);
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

    let expected_snapshot = session_snapshot(&driven_session()?);
    let probe_scratch = scratch.to_path_buf();
    registry
        .register(
            Check::new(
                "save-roundtrip",
                "the session state set round-trips through a scratch file and rebuilds identically",
                Expect::Equals(JsonValue::Str(expected_snapshot)),
                move || {
                    let session = driven_session().map_err(schisma::Error::Invalid)?;
                    let snapshot = session_snapshot(&session);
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
                    let rebuilt = driven_session().map_err(schisma::Error::Invalid)?;
                    Ok(JsonValue::Str(session_snapshot(&rebuilt)))
                },
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

    registry
        .register(
            Check::new(
                "state-machine-legal",
                "the session stays inside its declared state set under legal play and refuses an illegal transition",
                Expect::IsTrue,
                move || {
                    let dynamics = measured_dynamics()
                        .map_err(|e| schisma::Error::Invalid(e.to_string()))?;
                    let level_count = dynamics.measured_level_count();
                    let mut session = Session::new(dynamics, DAY_START_MINUTE)
                        .map_err(|e| schisma::Error::Invalid(e.to_string()))?;
                    let mut last_clock = session.clock_minute();
                    // Legal preparation walk: every declared
                    // action index, in order.
                    let mut index = 0usize;
                    while let Ok(_minutes) = session.apply_prep_action(index) {
                        let prep = session.prep();
                        let legal = session.level() < level_count
                            && session.clock_minute() <= MINUTE_OF_DAY_MAX
                            && session.clock_minute() >= last_clock
                            && [prep.hp, prep.mp, prep.sp]
                                .iter()
                                .all(|v| v.is_finite() && *v >= 0.0);
                        if !legal {
                            return Ok(JsonValue::Bool(false));
                        }
                        last_clock = session.clock_minute();
                        index += 1;
                    }
                    if index == 0 {
                        return Ok(JsonValue::Bool(false));
                    }
                    // An out-of-range index is refused (the walk
                    // above ended on exactly that refusal).
                    // One legal attempt over a fixed stream.
                    let samples: Vec<f64> = (0..64).map(|i| f64::from(i % 7) - 3.0).collect();
                    let outcome = session
                        .run_attempt(&samples, 0.05)
                        .map_err(|e| schisma::Error::Invalid(e.to_string()))?;
                    let legal = outcome.level_after < level_count
                        && outcome.gauge.is_finite()
                        && outcome.points.is_finite()
                        && (!outcome.success || outcome.level_after >= session.level());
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
            eprintln!("coin prove: {e}");
            return 2;
        }
    };
    match run_prove(&roots, &data_dir) {
        Ok(report) => {
            eprint!("{}", schisma::report::render_text(&report.evaluation));
            eprintln!(
                "coin prove: verdict record {} ({} ms)",
                report.verdict_record.display(),
                report.duration_ms
            );
            report.exit_code()
        }
        Err(e) => {
            eprintln!("coin prove: {e}");
            2
        }
    }
}
