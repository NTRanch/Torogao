//! Schisma proving for the Hypnosis Master title — the shipped
//! build testifying to its own freeze, census, conformance, and
//! determinism in situ, through the estate's `schisma` crate
//! (title embedding, evaluation of record 2026-12-19 §3: the
//! same six checks as Maji_Iki, against `torogao-hypnosis-core`,
//! with `census.rs` as the census check's home).
//!
//! Registered checks (host slug `torogao-hypnosis`):
//!
//! * `spec-freeze-verdict` — every file under the title's data
//!   tree hashes to the freeze digest banked at embedding time
//!   (FNV-1a, the title's own checksum discipline — see
//!   `save::checksum`).
//! * `asset-census-agree` — two independent enumerations agree:
//!   a recursive on-disk walk of the data tree versus the
//!   declared population in `census::data_files()`.
//! * `document-conformance` — every JSON document in the data
//!   tree parses, and the eight Conf tables the replay loads
//!   build through `cm::Tables::from_texts`.
//! * `replay-determinism` — the battery replay lands its banked
//!   final checksum (measured at the S2 position).
//! * `assets-complete` — the enumerated population is exactly
//!   the declared total.
//! * `save-roundtrip` — a fresh game state saved to a scratch
//!   slot and loaded back lands the same state checksum.
//!   Scratch only: never a player save.
//!
//! The schisma frame-check family is NOT registered here:
//! this title assembles characters from part data at the data
//! level but composites no part frames with geometry (its
//! character offsets are name-carried strings, not rects), so
//! there is no pack for the ghost/pop gates to judge. The
//! family registers where a title composites part frames —
//! Maji_Iki is that host.
//!
//! Evaluation points: the gate position (the `prove_gate`
//! test) and the shipped binary (first-run once per install,
//! observe-mode; the `prove` verb, exit 0/2). Kill switches:
//! `HYPNOSIS_PROVE=0`; compile feature `prove` (default on).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use schisma::{Check, Expect, JsonValue, Registry, Retention, Store};

use crate::census;
use crate::cm::Tables;
use crate::economy::GameState;
use crate::replay::{BATTERY_SCRIPT, replay};
use crate::save::{SaveOptions, load_slot, save_slot, state_checksum};

/// The schisma host slug for this title.
pub const HOST: &str = "torogao-hypnosis";

/// The banked battery-replay final checksum (measured firsthand
/// at the baseline of this embedding, 2026-12-19, from the
/// shipped `hypnosis-replay` binary over the frozen Conf
/// tables).
pub const REPLAY_CHECKSUM: &str = "003de7447c4b1d8c";

/// The freeze digest banked at embedding time: FNV-1a over the
/// sorted `relpath tag` lines of the whole data tree, computed
/// over the landed main tree (`4c45870e`).
pub const FREEZE_DIGEST: &str = "577ce099e50201af";

/// The eight Conf tables the replay surface loads.
pub const CONF_TABLES: [&str; 8] = [
    "ConfNPC",
    "ConfYDExp",
    "ConfNPCEXP",
    "ConfSkillCost",
    "ConfBtnSkillLV",
    "ConfShopItem",
    "ConfSXNeedYD",
    "ConfGameDefaultData",
];

/// Where the title's data tree lives for one proving run.
#[derive(Debug, Clone)]
pub struct Roots {
    /// The title's `data/` directory.
    pub data_root: PathBuf,
}

impl Roots {
    /// Resolve from the environment (`HYPNOSIS_DATA_DIR`), else
    /// the sibling title crate's data tree (the layout the
    /// replay binary's `HYPNOSIS_CONF_DIR` convention assumes).
    #[must_use]
    pub fn from_env() -> Roots {
        let data_root = std::env::var_os("HYPNOSIS_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../torogao-hypnosis/data")
            });
        Roots { data_root }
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

/// Whether in-binary proving is enabled: `HYPNOSIS_PROVE=0` is
/// the kill switch; anything else, including unset, proves.
#[must_use]
pub fn proving_enabled() -> bool {
    std::env::var("HYPNOSIS_PROVE")
        .map(|v| v != "0")
        .unwrap_or(true)
}

/// FNV-1a 64 over bytes — the title's own checksum discipline
/// (`save::checksum` over payload text), applied to file bytes.
fn fnv_hex(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// Recursive on-disk enumeration of the data tree: relative
/// paths with `/` separators.
fn enumerate_assets(root: &Path) -> schisma::Result<BTreeSet<String>> {
    let mut set = BTreeSet::new();
    let mut stack: Vec<PathBuf> = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).map_err(schisma::Error::from)? {
            let entry = entry.map_err(schisma::Error::from)?;
            let path = entry.path();
            let file_type = entry.file_type().map_err(schisma::Error::from)?;
            if file_type.is_dir() {
                stack.push(path);
            } else if file_type.is_file() {
                let rel = path
                    .strip_prefix(root)
                    .map_err(|_| {
                        schisma::Error::Invalid(format!(
                            "census path {} escapes the data tree",
                            path.display()
                        ))
                    })?
                    .to_string_lossy()
                    .replace('\\', "/");
                set.insert(rel);
            }
        }
    }
    Ok(set)
}

fn set_digest(set: &BTreeSet<String>) -> String {
    fnv_hex(
        set.iter()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
            .as_bytes(),
    )
}

/// The freeze digest over a population: sorted `relpath tag`
/// lines, hashed.
fn freeze_digest(root: &Path, set: &BTreeSet<String>) -> schisma::Result<String> {
    let mut text = String::new();
    for rel in set {
        let bytes = fs::read(root.join(rel)).map_err(schisma::Error::from)?;
        text.push_str(rel);
        text.push(' ');
        text.push_str(&fnv_hex(&bytes));
        text.push('\n');
    }
    Ok(fnv_hex(text.as_bytes()))
}

/// Load the Conf tables the replay surface loads.
fn load_tables(roots: &Roots) -> Result<Tables, String> {
    let conf = roots.data_root.join("conf");
    let mut texts: BTreeMap<String, String> = BTreeMap::new();
    for name in CONF_TABLES {
        let path = conf.join(format!("{name}.json"));
        let text =
            fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        texts.insert(name.to_string(), text);
    }
    Tables::from_texts(&texts).map_err(|e| e.to_string())
}

fn build_registry(roots: &Roots, scratch: &Path) -> Result<Registry, String> {
    let mut registry = Registry::new(HOST).map_err(|e| e.to_string())?;
    let tables = std::rc::Rc::new(load_tables(roots).ok());
    let expected_save = tables
        .as_ref()
        .as_ref()
        .map(|t| state_checksum(&GameState::new_game(t, 42)));

    let r = roots.clone();
    registry
        .register(
            Check::new(
                "spec-freeze-verdict",
                "every file in the data tree hashes to the freeze digest banked at embedding time",
                Expect::Equals(JsonValue::Str(FREEZE_DIGEST.to_string())),
                move || {
                    let set = enumerate_assets(&r.data_root)?;
                    freeze_digest(&r.data_root, &set).map(JsonValue::Str)
                },
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

    let declared: BTreeSet<String> = census::data_files()
        .iter()
        .map(ToString::to_string)
        .collect();
    let expected_census = set_digest(&declared);
    let r = roots.clone();
    registry
        .register(
            Check::new(
                "asset-census-agree",
                "the census module's declared population and an independent on-disk enumeration agree exactly",
                Expect::Equals(JsonValue::Str(expected_census)),
                move || Ok(JsonValue::Str(set_digest(&enumerate_assets(&r.data_root)?))),
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

    let r = roots.clone();
    registry
        .register(
            Check::new(
                "document-conformance",
                "every JSON document in the data tree parses and the Conf tables build",
                Expect::IsTrue,
                move || {
                    let set = enumerate_assets(&r.data_root)?;
                    for rel in &set {
                        if rel.ends_with(".json") {
                            let text = fs::read_to_string(r.data_root.join(rel))
                                .map_err(schisma::Error::from)?;
                            serde_json::from_str::<serde_json::Value>(&text).map_err(|e| {
                                schisma::Error::Invalid(format!("{rel} does not parse: {e}"))
                            })?;
                        }
                    }
                    Ok(JsonValue::Bool(load_tables(&r).is_ok()))
                },
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

    let r = roots.clone();
    registry
        .register(
            Check::new(
                "replay-determinism",
                "the battery replay lands its banked final checksum",
                Expect::Equals(JsonValue::Str(REPLAY_CHECKSUM.to_string())),
                move || {
                    let tables = load_tables(&r).map_err(schisma::Error::Invalid)?;
                    let outcome = replay(&tables, BATTERY_SCRIPT)
                        .map_err(|e| schisma::Error::Invalid(e.to_string()))?;
                    Ok(JsonValue::Str(outcome.final_checksum()))
                },
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

    let declared_total = census::data_files().len() as f64;
    let r = roots.clone();
    registry
        .register(
            Check::new(
                "assets-complete",
                "the enumerated asset population is exactly the declared total",
                Expect::Equals(JsonValue::Num(declared_total)),
                move || Ok(JsonValue::Num(enumerate_assets(&r.data_root)?.len() as f64)),
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

    let probe_scratch = scratch.to_path_buf();
    registry
        .register(
            Check::new(
                "save-roundtrip",
                "a fresh state saved to a scratch slot and loaded back lands the same state checksum",
                Expect::Equals(JsonValue::Str(
                    expected_save.unwrap_or_default(),
                )),
                move || {
                    let tables = tables.as_ref().as_ref().ok_or_else(|| {
                        schisma::Error::Invalid(
                            "Conf tables unavailable; save-roundtrip cannot be judged"
                                .to_string(),
                        )
                    })?;
                    let state = GameState::new_game(tables, 42);
                    let dir = probe_scratch.join("slot-dir");
                    let _ = fs::remove_dir_all(&dir);
                    save_slot(&dir, "prove-slot", &state, SaveOptions::default())
                        .map_err(|e| schisma::Error::Invalid(e.to_string()))?;
                    let loaded = load_slot(&dir, "prove-slot")
                        .map_err(|e| schisma::Error::Invalid(e.to_string()))?;
                    Ok(JsonValue::Str(state_checksum(&loaded.state)))
                },
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

    Ok(registry)
}

/// Prove the title in situ: register the checks over `roots`,
/// evaluate them, write the verdict record under `data_dir`.
///
/// # Errors
/// A message when the store cannot be opened or written or the
/// registry cannot be built. A broken title evaluates to a FAIL
/// verdict inside the returned report, not an error here.
pub fn run_prove(roots: &Roots, data_dir: &Path) -> Result<ProveReport, String> {
    let started = Instant::now();
    let mut store = Store::open(data_dir, Retention::default()).map_err(|e| e.to_string())?;
    store
        .record(
            HOST,
            "prove-start",
            JsonValue::object(vec![(
                "data-root",
                JsonValue::Str(roots.data_root.display().to_string()),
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
            eprintln!("hypnosis prove: {e}");
            return 2;
        }
    };
    match run_prove(&roots, &data_dir) {
        Ok(report) => {
            eprint!("{}", schisma::report::render_text(&report.evaluation));
            eprintln!(
                "hypnosis prove: verdict record {} ({} ms)",
                report.verdict_record.display(),
                report.duration_ms
            );
            report.exit_code()
        }
        Err(e) => {
            eprintln!("hypnosis prove: {e}");
            2
        }
    }
}

/// First-run proving for the shipped binary: once per install,
/// observe-mode; the report goes to stderr only, so the game's
/// stdout and exit semantics never change.
pub fn first_run_observe() {
    if !proving_enabled() {
        return;
    }
    let Ok(data_dir) = default_data_dir() else {
        return;
    };
    let marker = data_dir.join("first-run-done");
    if marker.exists() {
        return;
    }
    let roots = Roots::from_env();
    match run_prove(&roots, &data_dir) {
        Ok(report) => {
            let (pass, fail, error) = report.evaluation.counts();
            eprintln!(
                "hypnosis prove (first run): {} — {pass} pass / {fail} fail / {error} error; \
                 verdict record {}",
                report.evaluation.verdict(),
                report.verdict_record.display()
            );
            let _ = fs::write(&marker, b"done\n");
        }
        Err(e) => {
            eprintln!("hypnosis prove (first run): instrument error: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv_hex_matches_the_save_checksum_discipline() {
        // save::checksum is FNV-1a over the payload's bytes; the
        // prove digest must agree with it on text payloads.
        assert_eq!(fnv_hex(b"hypnosis"), crate::save::checksum("hypnosis"));
        assert_eq!(fnv_hex(b""), crate::save::checksum(""));
    }
}
