//! Schisma proving for the Maji_Iki title — the shipped build
//! testifying to its own freeze, census, conformance, determinism,
//! and frame quality in situ, through the estate's `schisma`
//! crate (title embedding, evaluation of record 2026-12-19 §3;
//! frame-check family per the ghost/pop fold determination
//! 2026-12-19 §1.1).
//!
//! Registered checks (host slug `torogao-maji-iki`):
//!
//! * `spec-freeze-verdict` — the nine S1 frozen documents hash to
//!   the freeze digest recorded at the S1 freeze (the pins are
//!   the S4 gate's `S1_FILE_HASHES`, carried here so the shipped
//!   build testifies to the same freeze the gate verified).
//! * `asset-census-agree` — two independent enumerations of the
//!   title's asset population agree: a recursive on-disk
//!   enumeration of the S1 and CSV directories versus the
//!   declared population (the nine S1 names plus the 18
//!   `FileId` census names).
//! * `document-conformance` — every frozen pose document parses
//!   and validates through `part_rig::Pose`, and the CSV tables
//!   load through `data::load_tables`.
//! * `replay-determinism` — the canonical replay lands its
//!   banked checksum (the S2/S4 value).
//! * `assets-complete` — the enumerated population is exactly
//!   the declared total (9 + 18 = 27).
//! * `save-roundtrip` — a fresh `GameState` written to a scratch
//!   directory, loaded back, and re-written produces byte-equal
//!   files. Scratch only: the probe never touches a player save.
//! * `frame-ghost-clean` / `frame-pop-clean` — the schisma
//!   frame-check family (external-probe pattern): the host
//!   invokes the standalone ghostpop CLI over a banked pack
//!   manifest and registers the returned observations at the
//!   package's frozen thresholds (ghost: max non-owner cluster
//!   px, AtMost 47 against the frozen 48 px floor; pop: max rho
//!   over judged transitions, AtMost 0.55, D attached as
//!   evidence). A probe that is absent, a manifest that is
//!   missing, a CLI error, or a pack whose transitions are all
//!   subthreshold (D < 3.0 — too small to judge, never called
//!   smooth) yields an ERROR outcome by name, never a PASS.
//!
//! Evaluation points: the S4-gate position (the `prove_gate`
//! test, full registry) and the shipped binary (first-run once
//! per install, observe-mode; the `prove` verb, exit 0/2).
//! Kill switches: `MAJI_IKI_PROVE=0` skips all in-binary
//! evaluation; the compile feature `prove` (default on) removes
//! the embedding entirely.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::time::Instant;

use schisma::{Check, Expect, JsonValue, Registry, Retention, Store};

use crate::data::{FileId, load_tables};
use crate::part_rig::{Clip, Pose, compose_frame, eval_clip};
use crate::replay::{canonical_script, run_replay};
use crate::save::{self, GameState, sha256_hex};
use crate::time_loop::Edition;

/// The schisma host slug for this title.
pub const HOST: &str = "torogao-maji-iki";

/// The banked canonical-replay checksum (S2 gate value, asserted
/// by the S4 gate battery).
pub const REPLAY_CHECKSUM: &str = "20dff6dbfebf5e65";

/// The S1 freeze pins: file name -> SHA-256 of record. Carried
/// from the S4 gate battery (`tests/s4_gate.rs`), which cites
/// S1-RECORD.md and the 2026-12-19 part-binding amendment.
/// The four pose pins are since the mesh-geometry amendment
/// of 2026-12-21 (mesh-fold RECORD): each part's mesh geometry
/// (sprite-part-mesh/1) folded into the pose documents.
pub const S1_FILE_HASHES: [(&str, &str); 9] = [
    (
        "import-report.json",
        "28ed69480a02779f4bec9b2c60945eff64e9dff4ee139e9f3d350ce75f3a5c5f",
    ),
    (
        "pose-8602.json",
        "24e60578a040619aa406e60ada44dc036599e87ec9557820d5b38d721d75bc68",
    ),
    (
        "pose-8603.json",
        "9185a7253930ac69b255a72ae3bf07b1b5dbbfb8c3590677ddb8238c5ecbdd82",
    ),
    (
        "pose-8604.json",
        "15eff8a761d3d871cba70937df337bd0f0810f75a21a14f5fc14e4a8ade22994",
    ),
    (
        "pose-8605.json",
        "46f3b5b6708388354a4e9459fa60f498dfc2612eb3f6add41698b6342354710b",
    ),
    (
        "reactions-8602.json",
        "4a4042c454e8ede268615cd42c2d5e49b6a26a6e092fbd65ceb5d2c06959616a",
    ),
    (
        "reactions-8603.json",
        "cf88e0494a4b51260db982697e544b93d99e0dff5587ee8ef5ac417d957dec87",
    ),
    (
        "reactions-8604.json",
        "2736ea8d5d0b7692661f01777645416f85e397ceca699f9ca61eb6c8a00fc636",
    ),
    (
        "reactions-8605.json",
        "a1f1931ad5f7b8356039b35ad59fdcd4ee9e5e90433ba4542aa17d5294935cc9",
    ),
];

/// Declared asset total: 9 S1 documents + 18 census CSV tables.
pub const ASSET_TOTAL: u64 = 27;

/// Frozen ghost threshold: clusters below 48 px are not ghosts;
/// the registered expectation is AtMost 47 (the largest clean
/// observation). The frozen value lives in the ghostpop
/// package's `thresholds.json`; this constant registers the
/// expectation AT that value, per the fold determination.
pub const GHOST_MAX_CLEAN_PX: f64 = 47.0;
/// Frozen pop threshold (tau_rho): a judged transition at or
/// above rho 0.55 is a POP. Registered as AtMost 0.55.
pub const POP_MAX_CLEAN_RHO: f64 = 0.55;
/// Frozen pop judgeability floor (d_min): a transition whose
/// endpoint distance D is below 3.0 is not judged.
pub const POP_D_MIN: f64 = 3.0;

/// Where the title's data of record lives for one proving run.
#[derive(Debug, Clone)]
pub struct Roots {
    /// The S1 frozen-document directory.
    pub s1_dir: PathBuf,
    /// The CSV table directory.
    pub csv_dir: PathBuf,
    /// The banked frame-pack directory (manifest + zones).
    pub pack_dir: PathBuf,
    /// The ghostpop package home (the directory holding the
    /// `ghostpop` package and its `thresholds.json`), when the
    /// external probe is installed on this machine.
    pub probe_home: Option<PathBuf>,
}

impl Roots {
    /// Resolve roots from the environment, falling back to the
    /// build seat layout the S4 gate uses (`MAJI_IKI_S1_DIR` /
    /// `MAJI_IKI_CSV_DIR`, else manifest-relative `s1-in` and
    /// `data/csv`). The pack directory defaults to `packs`
    /// under the schisma data directory; the probe home comes
    /// from `MAJI_IKI_GHOSTPOP_HOME` and is `None` (frame checks
    /// ERROR by name) when unset or not a ghostpop home.
    #[must_use]
    pub fn from_env() -> Roots {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let s1_dir = std::env::var_os("MAJI_IKI_S1_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| manifest.join("../../../s1-in"));
        let csv_dir = std::env::var_os("MAJI_IKI_CSV_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| manifest.join("../../../data/csv"));
        let pack_dir = std::env::var_os("MAJI_IKI_PACK_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                schisma::xdg_data_dir(HOST)
                    .map(|d| d.join("packs"))
                    .unwrap_or_else(|_| PathBuf::from("packs"))
            });
        let probe_home = std::env::var_os("MAJI_IKI_GHOSTPOP_HOME")
            .map(PathBuf::from)
            .filter(|p| p.join("ghostpop").join("cli.py").is_file());
        Roots {
            s1_dir,
            csv_dir,
            pack_dir,
            probe_home,
        }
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
    /// The verb's exit code: 0 on PASS, 2 on FAIL (tranche-1
    /// semantics).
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

/// Whether in-binary proving is enabled: `MAJI_IKI_PROVE=0` is
/// the kill switch; anything else, including unset, proves.
#[must_use]
pub fn proving_enabled() -> bool {
    std::env::var("MAJI_IKI_PROVE")
        .map(|v| v != "0")
        .unwrap_or(true)
}

/// The combined freeze digest over (name, sha256) lines.
fn freeze_digest<'a>(pairs: impl Iterator<Item = (&'a str, &'a str)>) -> String {
    let mut text = String::new();
    for (name, hash) in pairs {
        text.push_str(name);
        text.push(' ');
        text.push_str(hash);
        text.push('\n');
    }
    sha256_hex(text.as_bytes())
}

/// The declared asset population: `s1-in/<name>` for the nine
/// frozen documents, `csv/<name>` for the 18 census tables.
fn declared_assets() -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    for (name, _) in S1_FILE_HASHES {
        set.insert(format!("s1-in/{name}"));
    }
    for id in FileId::ALL {
        set.insert(format!("csv/{}", id.file_name()));
    }
    set
}

/// Independent on-disk enumeration of the same population:
/// every regular file directly inside the two directories.
fn enumerate_assets(roots: &Roots) -> schisma::Result<BTreeSet<String>> {
    let mut set = BTreeSet::new();
    for (dir, prefix) in [(&roots.s1_dir, "s1-in"), (&roots.csv_dir, "csv")] {
        let entries = fs::read_dir(dir).map_err(schisma::Error::from)?;
        for entry in entries {
            let entry = entry.map_err(schisma::Error::from)?;
            if entry.file_type().map_err(schisma::Error::from)?.is_file() {
                set.insert(format!("{prefix}/{}", entry.file_name().to_string_lossy()));
            }
        }
    }
    Ok(set)
}

fn set_digest(set: &BTreeSet<String>) -> String {
    sha256_hex(
        set.iter()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
            .as_bytes(),
    )
}

fn load_pose(roots: &Roots, path_id: u32) -> Result<Pose, String> {
    let pose_text = fs::read_to_string(roots.s1_dir.join(format!("pose-{path_id}.json")))
        .map_err(|e| format!("read pose {path_id}: {e}"))?;
    let reactions_text = fs::read_to_string(roots.s1_dir.join(format!("reactions-{path_id}.json")))
        .map_err(|e| format!("read reactions {path_id}: {e}"))?;
    Pose::from_json(&pose_text, Some(&reactions_text))
}

/// Digest of a save directory's files: sorted (name, sha256)
/// lines, hashed. Two writes of equal states digest equal
/// because the save encoding is deterministic.
fn save_dir_digest(dir: &Path) -> schisma::Result<String> {
    let mut names: Vec<String> = Vec::new();
    for entry in fs::read_dir(dir).map_err(schisma::Error::from)? {
        let entry = entry.map_err(schisma::Error::from)?;
        if entry.file_type().map_err(schisma::Error::from)?.is_file() {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    names.sort();
    let mut text = String::new();
    for name in &names {
        let bytes = fs::read(dir.join(name)).map_err(schisma::Error::from)?;
        text.push_str(name);
        text.push(' ');
        text.push_str(&sha256_hex(&bytes));
        text.push('\n');
    }
    Ok(sha256_hex(text.as_bytes()))
}

/// One full roundtrip in a scratch directory: write a fresh
/// state, load it back, re-write the loaded state, and return
/// the re-write's digest. The scratch lives under the proving
/// data directory — never near a player save.
fn save_roundtrip_digest(scratch: &Path) -> schisma::Result<String> {
    let first = scratch.join("first");
    let second = scratch.join("second");
    for dir in [&first, &second] {
        let _ = fs::remove_dir_all(dir);
        fs::create_dir_all(dir).map_err(schisma::Error::from)?;
    }
    let state = GameState::new();
    save::write_save(&first, &state)
        .map_err(|e| schisma::Error::Invalid(format!("write scratch save: {e}")))?;
    let loaded = save::load_save(&first)
        .map_err(|e| schisma::Error::Invalid(format!("load scratch save: {e}")))?;
    if loaded.state != state {
        return Ok("roundtrip-state-differs".to_string());
    }
    save::write_save(&second, &loaded.state)
        .map_err(|e| schisma::Error::Invalid(format!("re-write scratch save: {e}")))?;
    save_dir_digest(&second)
}

// ----------------------------------------------------------------
// Frame-check family (external probe: ghostpop CLI over a pack)
// ----------------------------------------------------------------

/// Evidence the frame probes attach to the run: the worst
/// observations, with D for pop, written to the probe log by
/// [`run_prove`] after evaluation.
#[derive(Debug, Clone, Default)]
pub struct FrameEvidence {
    /// Largest non-owner ghost cluster, px.
    pub ghost_max_cluster_px: Option<f64>,
    /// Largest rho over judged transitions.
    pub pop_max_rho: Option<f64>,
    /// The endpoint distance D of that transition.
    pub pop_max_rho_d: Option<f64>,
    /// The pack mode the verdict fed on (`contributor`, or the
    /// named weaker `frames-only` fallback).
    pub pack_mode: Option<String>,
}

fn probe_err(message: impl Into<String>) -> schisma::Error {
    schisma::Error::Invalid(message.into())
}

/// Run one ghostpop gate over a pack and parse its JSON report.
/// Exit 0 (clean/smooth) and exit 1 (flagged) both carry a
/// report; anything else is a CLI error, named as such.
fn run_ghostpop(probe_home: &Path, gate: &str, pack_dir: &Path) -> schisma::Result<JsonValue> {
    let manifest = pack_dir.join("pack.json");
    if !manifest.is_file() {
        return Err(probe_err(format!(
            "ghostpop manifest missing: {} (no pack banked at the gate position)",
            manifest.display()
        )));
    }
    // Zones come from the pack's rig when it carries one
    // (zones_from_rig carries the sibling-exclusion rects a
    // flat zones file cannot express), else its zones.json.
    let rig = pack_dir.join("rig.json");
    let zones = pack_dir.join("zones.json");
    let zone_args: Vec<std::ffi::OsString> = if rig.is_file() {
        vec!["--rig".into(), rig.into_os_string()]
    } else if zones.is_file() {
        vec!["--zones".into(), zones.into_os_string()]
    } else {
        return Err(probe_err(format!(
            "ghostpop zones source missing: neither {} nor {} in the pack",
            rig.display(),
            zones.display()
        )));
    };
    let output = Command::new("python3")
        .arg("-m")
        .arg("ghostpop.cli")
        .arg(gate)
        .arg("--manifest")
        .arg(&manifest)
        .args(&zone_args)
        .env("PYTHONPATH", probe_home)
        .output()
        .map_err(|e| probe_err(format!("ghostpop probe failed to start: {e}")))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    match output.status.code() {
        Some(0) | Some(1) => JsonValue::parse(&stdout).map_err(|e| {
            probe_err(format!(
                "ghostpop {gate} report unparseable: {e} (exit {})",
                output.status
            ))
        }),
        other => Err(probe_err(format!(
            "ghostpop {gate} CLI error: exit {other:?}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))),
    }
}

fn json_get<'a>(value: &'a JsonValue, key: &str) -> Option<&'a JsonValue> {
    match value {
        JsonValue::Obj(map) => map.get(key),
        _ => None,
    }
}

fn json_num(value: &JsonValue) -> Option<f64> {
    match value {
        JsonValue::Num(n) => Some(*n),
        _ => None,
    }
}

/// The ghost observation: the largest non-owner cluster, in px,
/// over every frame's evidence (0 when no frame carries any).
///
/// # Errors
/// A named error when the report is not the ghost gate's shape.
pub fn ghost_observation(report: &JsonValue) -> schisma::Result<f64> {
    if json_get(report, "gate").and_then(|g| match g {
        JsonValue::Str(s) => Some(s.as_str()),
        _ => None,
    }) != Some("ghost")
    {
        return Err(probe_err("ghostpop report is not a ghost report"));
    }
    let mut max_px = 0.0f64;
    if let Some(JsonValue::Arr(frames)) = json_get(report, "frames") {
        for frame in frames {
            if let Some(JsonValue::Arr(evidence)) = json_get(frame, "evidence") {
                for item in evidence {
                    if let Some(size) = json_get(item, "size").and_then(json_num) {
                        max_px = max_px.max(size);
                    }
                }
            }
        }
    }
    Ok(max_px)
}

/// The pop observation: the largest rho over *judged*
/// transitions (verdict POP or SMOOTH), with the D of that
/// transition. Transitions the gate calls SUBTHRESHOLD are not
/// judged: when a pack carries transitions but none is judged,
/// this is an error — a change too small to judge is never
/// called smooth. A pack with no transitions at all is likewise
/// not judged.
///
/// # Errors
/// A named error on a malformed report, an all-subthreshold
/// pack, or a transition-free pack.
pub fn pop_observation(report: &JsonValue) -> schisma::Result<(f64, f64)> {
    if json_get(report, "gate").and_then(|g| match g {
        JsonValue::Str(s) => Some(s.as_str()),
        _ => None,
    }) != Some("pop")
    {
        return Err(probe_err("ghostpop report is not a pop report"));
    }
    let mut judged: Option<(f64, f64)> = None;
    let mut saw_transition = false;
    let mut max_subthreshold_d = 0.0f64;
    if let Some(JsonValue::Obj(zones)) = json_get(report, "zones") {
        for transitions in zones.values() {
            if let JsonValue::Arr(transitions) = transitions {
                for tr in transitions {
                    saw_transition = true;
                    let verdict = json_get(tr, "verdict").and_then(|v| match v {
                        JsonValue::Str(s) => Some(s.as_str()),
                        _ => None,
                    });
                    let d = json_get(tr, "D").and_then(json_num).unwrap_or(0.0);
                    let rho = json_get(tr, "rho").and_then(json_num).unwrap_or(0.0);
                    match verdict {
                        Some("SUBTHRESHOLD") => {
                            max_subthreshold_d = max_subthreshold_d.max(d);
                        }
                        Some("POP") | Some("SMOOTH") => {
                            if judged.is_none_or(|(r, _)| rho > r) {
                                judged = Some((rho, d));
                            }
                        }
                        _ => {
                            return Err(probe_err(format!(
                                "ghostpop pop transition carries unknown verdict {verdict:?}"
                            )));
                        }
                    }
                }
            }
        }
    }
    match judged {
        Some(pair) => Ok(pair),
        None if saw_transition => Err(probe_err(format!(
            "subthreshold — not judged: every transition is below d_min {POP_D_MIN} \
             (largest D {max_subthreshold_d:.3}); a change too small to judge is never called smooth"
        ))),
        None => Err(probe_err(
            "no transitions detected — not judged: the pack shows no judged motion",
        )),
    }
}

fn frame_probe(
    roots: &Roots,
    gate: &str,
    evidence: &Rc<RefCell<FrameEvidence>>,
) -> schisma::Result<JsonValue> {
    let Some(probe_home) = &roots.probe_home else {
        return Err(probe_err(format!(
            "ghostpop probe absent: MAJI_IKI_GHOSTPOP_HOME does not name an installed \
             ghostpop package home; frame-{gate} cannot be judged on this machine"
        )));
    };
    let report = run_ghostpop(probe_home, gate, &roots.pack_dir)?;
    match gate {
        "ghost" => {
            let max_px = ghost_observation(&report)?;
            let mut ev = evidence.borrow_mut();
            ev.ghost_max_cluster_px = Some(max_px);
            ev.pack_mode = Some("contributor".to_string());
            Ok(JsonValue::Num(max_px))
        }
        "pop" => {
            let (rho, d) = pop_observation(&report)?;
            let mut ev = evidence.borrow_mut();
            ev.pop_max_rho = Some(rho);
            ev.pop_max_rho_d = Some(d);
            ev.pack_mode = Some("contributor".to_string());
            Ok(JsonValue::Num(rho))
        }
        other => Err(probe_err(format!("unknown ghostpop gate {other}"))),
    }
}

// ----------------------------------------------------------------
// The registry and the run
// ----------------------------------------------------------------

fn build_registry(
    roots: &Roots,
    scratch: &Path,
    evidence: &Rc<RefCell<FrameEvidence>>,
) -> Result<Registry, String> {
    let mut registry = Registry::new(HOST).map_err(|e| e.to_string())?;

    let expected_freeze = freeze_digest(S1_FILE_HASHES.iter().map(|(n, h)| (*n, *h)));
    let r = roots.clone();
    registry
        .register(
            Check::new(
                "spec-freeze-verdict",
                "the nine S1 frozen documents hash to the recorded freeze digest",
                Expect::Equals(JsonValue::Str(expected_freeze)),
                move || {
                    let mut pairs: Vec<(String, String)> = Vec::new();
                    for (name, _) in S1_FILE_HASHES {
                        let bytes = fs::read(r.s1_dir.join(name)).map_err(schisma::Error::from)?;
                        pairs.push((name.to_string(), sha256_hex(&bytes)));
                    }
                    let refs: Vec<(&str, &str)> = pairs
                        .iter()
                        .map(|(n, h)| (n.as_str(), h.as_str()))
                        .collect();
                    Ok(JsonValue::Str(freeze_digest(refs.into_iter())))
                },
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

    let expected_census = set_digest(&declared_assets());
    let r = roots.clone();
    registry
        .register(
            Check::new(
                "asset-census-agree",
                "the declared asset population and an independent on-disk enumeration agree exactly",
                Expect::Equals(JsonValue::Str(expected_census)),
                move || Ok(JsonValue::Str(set_digest(&enumerate_assets(&r)?))),
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

    let r = roots.clone();
    registry
        .register(
            Check::new(
                "document-conformance",
                "every frozen pose document parses and validates, and the CSV tables load",
                Expect::IsTrue,
                move || {
                    for path_id in [8602u32, 8603, 8604, 8605] {
                        let pose = load_pose(&r, path_id).map_err(probe_err)?;
                        if pose.sheet.cell_size != (64, 64)
                            || pose.sheet.texture_size != (2048, 2048)
                            || pose.clips.is_empty()
                        {
                            return Ok(JsonValue::Bool(false));
                        }
                    }
                    Ok(JsonValue::Bool(load_tables(&r.csv_dir).is_ok()))
                },
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

    registry
        .register(
            Check::new(
                "replay-determinism",
                "the canonical replay lands its banked checksum",
                Expect::Equals(JsonValue::Str(REPLAY_CHECKSUM.to_string())),
                move || {
                    let state = run_replay(Edition::Paid, 0xC0FFEE, &canonical_script());
                    Ok(JsonValue::Str(state.checksum_hex()))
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
                "the enumerated asset population is exactly the declared total",
                Expect::Equals(JsonValue::Num(ASSET_TOTAL as f64)),
                move || Ok(JsonValue::Num(enumerate_assets(&r)?.len() as f64)),
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

    let expected_save = save_roundtrip_digest(&scratch.join("expected"))
        .map_err(|e| format!("save-roundtrip expectation: {e}"))?;
    let probe_scratch = scratch.join("probe");
    registry
        .register(
            Check::new(
                "save-roundtrip",
                "a fresh state written to scratch, loaded, and re-written is byte-identical",
                Expect::Equals(JsonValue::Str(expected_save)),
                move || save_roundtrip_digest(&probe_scratch).map(JsonValue::Str),
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

    let r = roots.clone();
    let ev = Rc::clone(evidence);
    registry
        .register(
            Check::new(
                "frame-ghost-clean",
                "no non-owner feature cluster at or above the frozen 48 px floor in the banked pack",
                Expect::AtMost(GHOST_MAX_CLEAN_PX),
                move || frame_probe(&r, "ghost", &ev),
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

    let r = roots.clone();
    let ev = Rc::clone(evidence);
    registry
        .register(
            Check::new(
                "frame-pop-clean",
                "no judged transition at or above the frozen rho 0.55 in the banked pack",
                Expect::AtMost(POP_MAX_CLEAN_RHO),
                move || frame_probe(&r, "pop", &ev),
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

    Ok(registry)
}

/// Prove the title in situ: register the checks over `roots`,
/// evaluate them, write the verdict record and probe-log events
/// under `data_dir`.
///
/// # Errors
/// A message when the store cannot be opened or written, the
/// registry cannot be built, or the save-roundtrip expectation
/// cannot be established. A broken title is NOT an error here:
/// it evaluates to a FAIL verdict inside the returned report.
pub fn run_prove(roots: &Roots, data_dir: &Path) -> Result<ProveReport, String> {
    let started = Instant::now();
    let mut store = Store::open(data_dir, Retention::default()).map_err(|e| e.to_string())?;
    store
        .record(
            HOST,
            "prove-start",
            JsonValue::object(vec![
                ("s1-dir", JsonValue::Str(roots.s1_dir.display().to_string())),
                (
                    "csv-dir",
                    JsonValue::Str(roots.csv_dir.display().to_string()),
                ),
                (
                    "pack-dir",
                    JsonValue::Str(roots.pack_dir.display().to_string()),
                ),
            ]),
        )
        .map_err(|e| e.to_string())?;

    let scratch = data_dir.join("save-roundtrip-scratch");
    let evidence = Rc::new(RefCell::new(FrameEvidence::default()));
    let registry = build_registry(roots, &scratch, &evidence)?;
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
    {
        let ev = evidence.borrow();
        if ev.ghost_max_cluster_px.is_some() || ev.pop_max_rho.is_some() {
            store
                .record(
                    HOST,
                    "frame-evidence",
                    JsonValue::object(vec![
                        (
                            "ghost-max-cluster-px",
                            ev.ghost_max_cluster_px
                                .map(JsonValue::Num)
                                .unwrap_or(JsonValue::Null),
                        ),
                        (
                            "pop-max-rho",
                            ev.pop_max_rho
                                .map(JsonValue::Num)
                                .unwrap_or(JsonValue::Null),
                        ),
                        (
                            "pop-max-rho-d",
                            ev.pop_max_rho_d
                                .map(JsonValue::Num)
                                .unwrap_or(JsonValue::Null),
                        ),
                        (
                            "pack-mode",
                            ev.pack_mode
                                .clone()
                                .map(JsonValue::Str)
                                .unwrap_or(JsonValue::Null),
                        ),
                    ]),
                )
                .map_err(|e| e.to_string())?;
        }
    }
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

/// Bank the frame pack at the gate position when none is
/// banked yet: emission is the S4 render position's act, and
/// the in-situ verb banks the pack under the data directory on
/// first use so the frame checks have a pack of record to
/// re-judge. A failed emission is not hidden: the frame checks
/// then ERROR by name (manifest missing).
fn ensure_pack_banked(roots: &Roots) {
    if roots.pack_dir.join("pack.json").is_file() {
        return;
    }
    let _ = emit_pack(roots, 8602, &roots.pack_dir);
}

/// The `prove` verb: evaluate and print the human report to
/// stderr (stdout stays the title's own), returning the verb's
/// exit code (0 PASS, 2 FAIL or instrument error).
#[must_use]
pub fn prove_verb() -> i32 {
    let roots = Roots::from_env();
    ensure_pack_banked(&roots);
    let data_dir = match default_data_dir() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("maji-iki prove: {e}");
            return 2;
        }
    };
    match run_prove(&roots, &data_dir) {
        Ok(report) => {
            eprint!("{}", schisma::report::render_text(&report.evaluation));
            eprintln!(
                "maji-iki prove: verdict record {} ({} ms)",
                report.verdict_record.display(),
                report.duration_ms
            );
            report.exit_code()
        }
        Err(e) => {
            eprintln!("maji-iki prove: {e}");
            2
        }
    }
}

/// First-run proving for the shipped binary: once per install
/// (a marker under the data directory), observe-mode — the
/// verdict is reported on stderr and recorded; the game's own
/// output and exit semantics never change. The kill switch and
/// a completed first run both skip silently.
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
    ensure_pack_banked(&roots);
    match run_prove(&roots, &data_dir) {
        Ok(report) => {
            let (pass, fail, error) = report.evaluation.counts();
            eprintln!(
                "maji-iki prove (first run): {} — {pass} pass / {fail} fail / {error} error; \
                 verdict record {}",
                report.evaluation.verdict(),
                report.verdict_record.display()
            );
            let _ = fs::write(&marker, b"done\n");
        }
        Err(e) => {
            eprintln!("maji-iki prove (first run): instrument error: {e}");
        }
    }
}

// ----------------------------------------------------------------
// Pack emission (the S4 render position)
// ----------------------------------------------------------------

/// Frames emitted per pack.
/// Frames emitted per pack.
pub const PACK_FRAMES: usize = 24;

/// Plate edge, px (the sheet's cell size).
const PLATE_PX: i64 = 64;

/// A part plate's RGB colour. The palette is chosen outside
/// every ghostpop feature rule (not dark, not heart, not
/// pink-mark, not red-interior), so a structural part can never
/// itself become feature evidence.
fn plate_colour(part_id: i64) -> (u8, u8, u8) {
    const PALETTE: [(u8, u8, u8); 6] = [
        (240, 200, 60),
        (80, 200, 120),
        (120, 190, 240),
        (200, 220, 90),
        (90, 210, 200),
        (250, 170, 70),
    ];
    PALETTE[(part_id.unsigned_abs() as usize) % PALETTE.len()]
}

/// The face plate: skin base with two dark-neutral eye bars.
fn face_plate() -> Vec<u8> {
    let mut px = solid_plate((232, 192, 168));
    for y in 18..24 {
        for x in 8..26 {
            set_px(&mut px, x, y, (30, 28, 26));
        }
        for x in 38..56 {
            set_px(&mut px, x, y, (30, 28, 26));
        }
    }
    px
}

/// The front-face plate for one UV cell: skin base with the
/// mouth mark. Cell (0, 0) is the closed mouth (a thin line);
/// any other cell is an open mouth (a taller mark) — the two
/// shapes the reaction clip steps between.
fn front_face_plate(cell: (i64, i64)) -> Vec<u8> {
    let mut px = solid_plate((232, 192, 168));
    if cell == (0, 0) {
        for y in 44..47 {
            for x in 24..40 {
                set_px(&mut px, x, y, (240, 120, 140));
            }
        }
    } else {
        for y in 41..50 {
            for x in 24..40 {
                set_px(&mut px, x, y, (240, 120, 140));
            }
        }
    }
    px
}

/// The tear-drop plate for one UV cell: transparent but for a
/// small blue droplet that steps down the plate as the cell
/// index grows — the tear animation's successive shapes.
/// Cell (0, 0) carries no droplet yet.
fn drop_plate(cell: (i64, i64)) -> Vec<u8> {
    let mut px = vec![0u8; (PLATE_PX * PLATE_PX * 4) as usize];
    let step = cell.0 + cell.1;
    if step <= 0 {
        return px;
    }
    let y0 = 16 + step * 6;
    let h = if step >= 3 { 9 } else { 7 };
    for y in y0..(y0 + h).min(PLATE_PX) {
        for x in 29..34 {
            set_px(&mut px, x, y, (90, 140, 220));
        }
    }
    px
}

/// The plate for one part in one UV cell.
fn plate_for(part: &crate::part_rig::SheetPart, cell: (i64, i64)) -> Vec<u8> {
    match part.name.as_str() {
        "Face" => face_plate(),
        "FFace" => front_face_plate(cell),
        "Drop" | "FDrop" => drop_plate(cell),
        _ => solid_plate(plate_colour(part.part_id)),
    }
}

fn solid_plate(rgb: (u8, u8, u8)) -> Vec<u8> {
    let mut px = vec![0u8; (PLATE_PX * PLATE_PX * 4) as usize];
    for i in 0..(PLATE_PX * PLATE_PX) as usize {
        px[i * 4] = rgb.0;
        px[i * 4 + 1] = rgb.1;
        px[i * 4 + 2] = rgb.2;
        px[i * 4 + 3] = 255;
    }
    px
}

fn set_px(px: &mut [u8], x: i64, y: i64, rgb: (u8, u8, u8)) {
    if x < 0 || y < 0 || x >= PLATE_PX || y >= PLATE_PX {
        return;
    }
    let i = ((y * PLATE_PX + x) * 4) as usize;
    px[i] = rgb.0;
    px[i + 1] = rgb.1;
    px[i + 2] = rgb.2;
    px[i + 3] = 255;
}

/// Minimal PNG writer (RGBA8, zlib stored blocks): the pack
/// emitter is std-only, like everything else in this crate.
fn write_png(path: &Path, w: i64, h: i64, rgba: &[u8]) -> Result<(), String> {
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let mut crc_data = kind.to_vec();
        crc_data.extend_from_slice(data);
        out.extend_from_slice(&crc32(&crc_data).to_be_bytes());
    }
    let mut raw: Vec<u8> = Vec::new();
    for y in 0..h {
        raw.push(0);
        raw.extend_from_slice(&rgba[(y * w * 4) as usize..((y + 1) * w * 4) as usize]);
    }
    let mut z: Vec<u8> = vec![0x78, 0x01];
    let mut offset = 0usize;
    while offset < raw.len() {
        let block = (raw.len() - offset).min(65535);
        z.push(if offset + block == raw.len() { 1 } else { 0 });
        z.extend_from_slice(&(block as u16).to_le_bytes());
        z.extend_from_slice(&(!(block as u16)).to_le_bytes());
        z.extend_from_slice(&raw[offset..offset + block]);
        offset += block;
    }
    let mut adler = (1u32, 0u32);
    for &b in &raw {
        adler.0 = (adler.0 + u32::from(b)) % 65521;
        adler.1 = (adler.1 + adler.0) % 65521;
    }
    z.extend_from_slice(&((adler.1 << 16) | adler.0).to_be_bytes());
    let mut png: Vec<u8> = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr: Vec<u8> = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"IDAT", &z);
    chunk(&mut png, b"IEND", &[]);
    fs::write(path, png).map_err(|e| format!("write {}: {e}", path.display()))
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Rasterize one plate under a composed part transform:
/// destination = pos + R(euler_z) · (scale · source), sampled
/// nearest-neighbour by inverse mapping. Scale factors are
/// clamped to [0.05, 4] — the rig carries bookkeeping scales
/// far outside any drawable range (the Back part's 900x), and
/// a census plate stays legible at the clamp. Returns the
/// RGBA buffer, its size, and its integer origin; the
/// fractional translation is baked into the sampling, so the
/// origin is exact.
fn rasterize(
    plate: &[u8],
    pos: (f64, f64),
    euler_z: f64,
    scale: (f64, f64),
) -> (Vec<u8>, i64, i64, i64, i64) {
    let sx = scale.0.clamp(0.05, 4.0);
    let sy = scale.1.clamp(0.05, 4.0);
    let (sin, cos) = euler_z.sin_cos();
    let p = PLATE_PX as f64;
    let corners = [(0.0, 0.0), (p, 0.0), (0.0, p), (p, p)];
    let (mut min_x, mut min_y) = (f64::MAX, f64::MAX);
    let (mut max_x, mut max_y) = (f64::MIN, f64::MIN);
    for (cx, cy) in corners {
        let dx = pos.0 + cos * sx * cx - sin * sy * cy;
        let dy = pos.1 + sin * sx * cx + cos * sy * cy;
        min_x = min_x.min(dx);
        min_y = min_y.min(dy);
        max_x = max_x.max(dx);
        max_y = max_y.max(dy);
    }
    let ox = min_x.floor() as i64;
    let oy = min_y.floor() as i64;
    let w = (max_x.ceil() as i64 - ox).max(1);
    let h = (max_y.ceil() as i64 - oy).max(1);
    let mut out = vec![0u8; (w * h * 4) as usize];
    // Inverse: src = S^-1 · R^-1 · (dst - pos).
    for dy in 0..h {
        for dx in 0..w {
            let vx = (ox + dx) as f64 + 0.5 - pos.0;
            let vy = (oy + dy) as f64 + 0.5 - pos.1;
            let rx = (cos * vx + sin * vy) / sx;
            let ry = (-sin * vx + cos * vy) / sy;
            let (ix, iy) = (rx.floor() as i64, ry.floor() as i64);
            if ix < 0 || iy < 0 || ix >= PLATE_PX || iy >= PLATE_PX {
                continue;
            }
            let s = ((iy * PLATE_PX + ix) * 4) as usize;
            let d = ((dy * w + dx) * 4) as usize;
            out[d..d + 4].copy_from_slice(&plate[s..s + 4]);
        }
    }
    (out, w, h, ox, oy)
}

/// Emit a frame pack for `pose_id` into `out_dir`: the base
/// clip composed with the mouth reaction clip, each part
/// rasterized from its composed TRS + UV cell at
/// [`PACK_FRAMES`] phases. Plates are clean-room flat-shaded
/// constructions (one per part and UV cell — skin + eye bars
/// for the face, skin + the cell's mouth mark for the front
/// face, a stepping droplet for the tear parts, palette solids
/// elsewhere); no studied-game texture pixels are used. The
/// part_id-0 carrier (`T_POS…(additive offset)`) is not drawn:
/// its composed position is applied to every layer as the
/// additive offset its name declares. Returns the pack dir.
pub fn emit_pack(roots: &Roots, pose_id: u32, out_dir: &Path) -> Result<PathBuf, String> {
    let pose = load_pose(roots, pose_id)?;
    let find_clip = |name: &str| -> Result<&Clip, String> {
        pose.clips
            .iter()
            .find(|c| c.name == name)
            .ok_or_else(|| format!("pose {} carries no clip {name:?}", pose.name))
    };
    let base = find_clip("base-female")?;
    let mouth_clip = find_clip("旧ビクン再現(口)")?;
    let parts_dir = out_dir.join("parts");
    fs::create_dir_all(&parts_dir).map_err(|e| format!("create pack dir: {e}"))?;

    let mut ordered: Vec<&crate::part_rig::SheetPart> = pose.sheet.parts.iter().collect();
    ordered.sort_by_key(|p| p.draw_order);

    // Compose every frame first: the canvas and zone rects
    // need the whole travel union before anything is written.
    struct Placed {
        part_idx: usize,
        variant: String,
        rgba: Vec<u8>,
        w: i64,
        h: i64,
        x: i64,
        y: i64,
    }
    let mut frames: Vec<Vec<Placed>> = Vec::new();
    let mut carrier0: Option<(f64, f64)> = None;
    let mut face_union: Option<(i64, i64, i64, i64)> = None;
    let mut fface_union: Option<(i64, i64, i64, i64)> = None;
    let mut min_x = i64::MAX;
    let mut min_y = i64::MAX;
    let mut max_x = i64::MIN;
    let mut max_y = i64::MIN;
    fn grow(u: &mut Option<(i64, i64, i64, i64)>, x: i64, y: i64, w: i64, h: i64) {
        match u {
            Some(v) => {
                v.0 = v.0.min(x);
                v.1 = v.1.min(y);
                v.2 = v.2.max(x + w);
                v.3 = v.3.max(y + h);
            }
            None => *u = Some((x, y, x + w, y + h)),
        }
    }
    for i in 0..PACK_FRAMES {
        let t = i as f64 / PACK_FRAMES as f64;
        let composed = compose_frame(&eval_clip(base, t), &[eval_clip(mouth_clip, t)]);
        // The additive-offset carrier: part_id 0, never drawn.
        let carrier = composed.get(&0).map(|st| {
            (
                st.pos_milli[0] as f64 / 1000.0,
                st.pos_milli[1] as f64 / 1000.0,
            )
        });
        let c0 = *carrier0.get_or_insert(carrier.unwrap_or((0.0, 0.0)));
        let delta = carrier
            .map(|c| (c.0 - c0.0, c.1 - c0.1))
            .unwrap_or((0.0, 0.0));
        let mut placed: Vec<Placed> = Vec::new();
        for (part_idx, part) in ordered.iter().enumerate() {
            if part.part_id == 0 {
                continue;
            }
            let Some(state) = composed.get(&part.part_id) else {
                continue;
            };
            let cell = state.uv_cell.unwrap_or(part.home_cell);
            let plate = plate_for(part, cell);
            let pos = (
                state.pos_milli[0] as f64 / 1000.0 + delta.0,
                state.pos_milli[1] as f64 / 1000.0 + delta.1,
            );
            let (rgba, w, h, ox, oy) = rasterize(
                &plate,
                pos,
                state.euler_millirad[2] as f64 / 1000.0,
                (
                    state.scale_milli_pct[0] as f64 / 100_000.0,
                    state.scale_milli_pct[1] as f64 / 100_000.0,
                ),
            );
            match part.name.as_str() {
                "Face" => grow(&mut face_union, ox, oy, w, h),
                "FFace" => grow(&mut fface_union, ox, oy, w, h),
                _ => {}
            }
            min_x = min_x.min(ox);
            min_y = min_y.min(oy);
            max_x = max_x.max(ox + w);
            max_y = max_y.max(oy + h);
            placed.push(Placed {
                part_idx,
                variant: format!("cell-{}-{}", cell.0, cell.1),
                rgba,
                w,
                h,
                x: ox,
                y: oy,
            });
        }
        frames.push(placed);
    }
    let off_x = 40 - min_x;
    let off_y = 40 - min_y;
    let canvas_w = max_x - min_x + 80;
    let canvas_h = max_y - min_y + 80;

    let mut frames_json: Vec<String> = Vec::new();
    for (i, placed) in frames.iter().enumerate() {
        let mut sanctioned: Vec<&str> = placed.iter().map(|p| p.variant.as_str()).collect();
        sanctioned.sort_unstable();
        sanctioned.dedup();
        let sanctioned_json = sanctioned
            .iter()
            .map(|v| format!("\"{}\"", json_escape(v)))
            .collect::<Vec<_>>()
            .join(",");
        let mut layers_json: Vec<String> = Vec::new();
        for p in placed {
            let part = ordered[p.part_idx];
            let file = format!("parts/f{i:02}-{}.png", part.part_id);
            write_png(
                &parts_dir.join(format!("f{i:02}-{}.png", part.part_id)),
                p.w,
                p.h,
                &p.rgba,
            )?;
            layers_json.push(format!(
                "{{\"name\":\"{}\",\"variant\":\"{}\",\"file\":\"{}\",\"x\":{},\"y\":{}}}",
                json_escape(&part.name),
                json_escape(&p.variant),
                file,
                p.x + off_x,
                p.y + off_y
            ));
        }
        frames_json.push(format!(
            "{{\"state\":\"base\",\"sanctioned\":[{sanctioned_json}],\"dy_head\":0,\"blink\":false,\"layers\":[{}]}}",
            layers_json.join(",")
        ));
    }
    let manifest = format!(
        "{{\"canvas\":[{canvas_w},{canvas_h}],\"background\":[18,16,24],\
         \"note\":\"clean-room flat-shaded part plates (one per part and UV cell), \
         rasterized per frame from the compositor's composed TRS + UV state; \
         the part_id-0 additive-offset carrier is applied to every layer, not drawn; \
         no studied-game texture pixels\",\
         \"frames\":[{}]}}",
        frames_json.join(",")
    );
    fs::write(out_dir.join("pack.json"), manifest)
        .map_err(|e| format!("write pack manifest: {e}"))?;

    let mut zones: Vec<String> = Vec::new();
    if let Some((x0, y0, x1, y1)) = face_union {
        zones.push(format!(
            "{{\"cls\":\"face-eyes\",\"kind\":\"eye\",\"owner\":\"Face\",\"rect\":[{},{},{},{}],\"margin\":6}}",
            x0 + off_x,
            y0 + off_y,
            x1 + off_x,
            y1 + off_y
        ));
    }
    if let Some((x0, y0, x1, y1)) = fface_union {
        // The mouth mark sits in the plate's lower centre.
        zones.push(format!(
            "{{\"cls\":\"face-mouth\",\"kind\":\"mouth\",\"owner\":\"FFace\",\"rect\":[{},{},{},{}],\"margin\":6}}",
            x0 + off_x + 16,
            y0 + off_y + 34,
            x1 + off_x - 16,
            y1 + off_y
        ));
    }
    if zones.is_empty() {
        return Err("pose carries neither Face nor FFace part; no zones to declare".to_string());
    }
    fs::write(out_dir.join("zones.json"), format!("[{}]", zones.join(",")))
        .map_err(|e| format!("write pack zones: {e}"))?;
    Ok(out_dir.to_path_buf())
}
#[cfg(test)]
mod tests {
    use super::*;

    fn ghost_report(sizes: &[u32]) -> JsonValue {
        let frames: Vec<JsonValue> = sizes
            .iter()
            .map(|&s| {
                JsonValue::object(vec![(
                    "evidence",
                    JsonValue::Arr(vec![JsonValue::object(vec![(
                        "size",
                        JsonValue::Num(f64::from(s)),
                    )])]),
                )])
            })
            .collect();
        JsonValue::object(vec![
            ("gate", JsonValue::Str("ghost".to_string())),
            ("frames", JsonValue::Arr(frames)),
        ])
    }

    #[test]
    fn ghost_observation_takes_the_largest_cluster() {
        assert_eq!(
            ghost_observation(&ghost_report(&[12, 47, 3])).unwrap(),
            47.0
        );
        assert_eq!(ghost_observation(&ghost_report(&[])).unwrap(), 0.0);
    }

    #[test]
    fn ghost_observation_at_the_floor_is_a_fail_observation() {
        // 48 px is the frozen floor: the observation reaches it
        // and AtMost 47 judges it FAIL.
        let observed = ghost_observation(&ghost_report(&[48])).unwrap();
        assert!(observed > GHOST_MAX_CLEAN_PX);
    }

    fn pop_report(transitions: &[(&str, f64, f64)]) -> JsonValue {
        let trs: Vec<JsonValue> = transitions
            .iter()
            .map(|(v, d, r)| {
                JsonValue::object(vec![
                    ("verdict", JsonValue::Str(v.to_string())),
                    ("D", JsonValue::Num(*d)),
                    ("rho", JsonValue::Num(*r)),
                ])
            })
            .collect();
        JsonValue::object(vec![
            ("gate", JsonValue::Str("pop".to_string())),
            (
                "zones",
                JsonValue::object(vec![("face-mouth", JsonValue::Arr(trs))]),
            ),
        ])
    }

    #[test]
    fn pop_observation_convicts_the_i2_windows() {
        // The I2 regression of record: D 14.0 / rho 1.83 and
        // D 26.1 / rho 0.72 both exceed the frozen rho.
        let (rho, d) = pop_observation(&pop_report(&[("POP", 14.0, 1.83)])).unwrap();
        assert_eq!((rho, d), (1.83, 14.0));
        assert!(rho > POP_MAX_CLEAN_RHO);
        let (rho, d) = pop_observation(&pop_report(&[("POP", 26.1, 0.72)])).unwrap();
        assert_eq!((rho, d), (0.72, 26.1));
        assert!(rho > POP_MAX_CLEAN_RHO);
    }

    #[test]
    fn pop_observation_subthreshold_is_an_error_not_a_pass() {
        let err = pop_observation(&pop_report(&[("SUBTHRESHOLD", 2.0, 0.9)]))
            .expect_err("all-subthreshold must not judge");
        assert!(
            err.to_string().contains("subthreshold — not judged"),
            "{err}"
        );
    }

    #[test]
    fn pop_observation_smooth_judged_transition_passes() {
        let (rho, d) = pop_observation(&pop_report(&[
            ("SUBTHRESHOLD", 1.0, 0.5),
            ("SMOOTH", 20.0, 0.12),
        ]))
        .unwrap();
        assert_eq!((rho, d), (0.12, 20.0));
    }

    #[test]
    fn freeze_digest_is_stable_over_the_pins() {
        let a = freeze_digest(S1_FILE_HASHES.iter().map(|(n, h)| (*n, *h)));
        let b = freeze_digest(S1_FILE_HASHES.iter().map(|(n, h)| (*n, *h)));
        assert_eq!(a, b);
        assert_eq!(a.len(), 64);
    }
}
