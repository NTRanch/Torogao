//! The golden corpus: torogao-graph's regression gate.
//!
//! The corpus is a fixed set of graphs × seeds spanning
//! the executor's implemented surface, each pinned to a
//! reference — a byte hash where the path is
//! deterministic, channel-statistic bands where GPU
//! arithmetic makes hashes brittle. `corpus check`
//! re-renders every entry through the executor and
//! compares; a mismatch is a regression, reported by
//! entry name. The coverage rule gives the gate teeth:
//! every class in [`IMPLEMENTED_CLASSES`] must be
//! exercised by at least one entry, so a landing that
//! adds an op without adding its corpus entry turns the
//! gate red by name until it does.
//!
//! References are pinned only by `corpus baseline`, a
//! deliberate act that carries a recorded reason; the
//! kind of each reference is decided by measurement at
//! baseline time (repeat renders: all-identical bytes
//! pin a hash, any divergence pins statistic bands
//! derived from the measured spread). `check` never
//! writes the manifest.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use candle_core::Device;
use serde::{Deserialize, Serialize};

use crate::error::{GraphError, Result};
use crate::exec::IMPLEMENTED_CLASSES;
use crate::graph::{sha256_file, Graph};
use crate::registry::Registry;
use crate::Executor;

/// The manifest format version this gate reads.
pub const MANIFEST_VERSION: u32 = 1;

/// Maximum entries in one corpus manifest.
pub const MAX_CORPUS_ENTRIES: usize = 256;

/// Maximum manifest size in bytes (256 KiB): manifests
/// are hand-reviewed text; the bound refuses a corrupt
/// or hostile document before it is parsed.
pub const MAX_MANIFEST_BYTES: u64 = 256 * 1024;

/// Maximum pixels in one rendered output the statistics
/// path will decode (64 Mpx — the seed corpus's largest
/// frame is under 1 Mpx; the bound is headroom, not a
/// target).
pub const MAX_OUTPUT_PIXELS: u64 = 64 * 1024 * 1024;

/// Fewest repeat renders a baseline may rest on: a pin
/// from a single run carries no variance evidence.
pub const MIN_BASELINE_RUNS: usize = 2;

/// Most repeat renders one baseline performs per entry.
pub const MAX_BASELINE_RUNS: usize = 16;

/// Default repeat renders per baseline entry.
pub const DEFAULT_BASELINE_RUNS: usize = 4;

/// How a corpus entry's reference is pinned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReferenceKind {
    /// Byte-hash reference: repeat renders were
    /// byte-identical, so the output's SHA-256 is the
    /// reference.
    #[serde(rename = "sha256")]
    Sha256,
    /// Statistic-band reference: repeat renders diverged
    /// in bytes, so per-channel mean/std bands derived
    /// from the measured spread are the reference.
    #[serde(rename = "stats-band")]
    StatsBand,
    /// No reference yet: the entry exists (and covers
    /// its classes) but the gate cannot pass until a
    /// baseline pins it.
    #[serde(rename = "unpinned")]
    Unpinned,
}

impl ReferenceKind {
    /// The manifest spelling of the kind.
    pub fn label(self) -> &'static str {
        match self {
            Self::Sha256 => "sha256",
            Self::StatsBand => "stats-band",
            Self::Unpinned => "unpinned",
        }
    }
}

/// One channel's statistic band plus the measurements
/// it was derived from. The band is the observed range
/// widened by its own width on each side; the measured
/// extremes are stored beside it so the derivation is
/// reproducible from the manifest alone.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelBand {
    /// Lowest in-band channel mean.
    pub mean_lo: f64,
    /// Highest in-band channel mean.
    pub mean_hi: f64,
    /// Lowest in-band channel standard deviation.
    pub std_lo: f64,
    /// Highest in-band channel standard deviation.
    pub std_hi: f64,
    /// Smallest mean measured at baseline time.
    pub measured_mean_min: f64,
    /// Largest mean measured at baseline time.
    pub measured_mean_max: f64,
    /// Smallest std measured at baseline time.
    pub measured_std_min: f64,
    /// Largest std measured at baseline time.
    pub measured_std_max: f64,
}

/// The three channels' bands for one entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BandSet {
    /// Red channel band.
    pub r: ChannelBand,
    /// Green channel band.
    pub g: ChannelBand,
    /// Blue channel band.
    pub b: ChannelBand,
}

/// One corpus entry: a graph, its pin, and its evidence.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CorpusEntry {
    /// Stable entry id, used in every report line.
    pub name: String,
    /// Graph document path, relative to the corpus dir.
    pub graph: String,
    /// The graph's identity hash under the crate's
    /// canonicalisation.
    pub graph_sha256: String,
    /// The graph's KSampler seed (the graph document is
    /// the parameter of record; this is for readers).
    pub seed: u64,
    /// The SaveImage file name this entry compares.
    pub output_file: String,
    /// The op classes this graph exercises, written at
    /// baseline time and recomputed by the gate on every
    /// run — a disagreement is drift.
    #[serde(default)]
    pub covers: Vec<String>,
    /// How the reference is pinned.
    pub reference_kind: ReferenceKind,
    /// The pinned output SHA-256 (`sha256` kind only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_sha256: Option<String>,
    /// Repeat renders the pin rests on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat_runs: Option<usize>,
    /// Of those, the runs byte-identical to the pinned
    /// hash (for `stats-band`, the runs matching the
    /// modal hash).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identical_runs: Option<usize>,
    /// Why this reference was pinned, recorded at
    /// baseline time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_reason: Option<String>,
    /// When this reference was pinned (YYYY-MM-DD).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_date: Option<String>,
    /// The statistic bands (`stats-band` kind only).
    /// Last field on purpose: TOML emits tables after
    /// values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<BandSet>,
}

/// The corpus manifest document (`corpus.toml`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CorpusManifest {
    /// Manifest format version ([`MANIFEST_VERSION`]).
    pub version: u32,
    /// Provenance: the device class the references were
    /// pinned on. References are only valid measured on
    /// that class; the string is recorded, not parsed.
    pub pinned_device: String,
    /// Every corpus entry, in manifest order.
    #[serde(default)]
    pub entry: Vec<CorpusEntry>,
}

/// Per-channel statistics of one rendered frame.
#[derive(Debug, Clone, Copy)]
pub struct ChannelStats {
    /// Per-channel means (r, g, b), 0..=255.
    pub mean: [f64; 3],
    /// Per-channel population standard deviations.
    pub std: [f64; 3],
    /// Pixel count the statistics were computed over.
    pub pixels: u64,
}

/// One entry's verdict in a check run.
#[derive(Debug, Clone)]
pub struct EntryVerdict {
    /// The entry name.
    pub name: String,
    /// The verdict class.
    pub verdict: Verdict,
    /// What was found, stated plainly.
    pub detail: String,
}

/// The verdict classes a check run reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Output matches the pinned reference.
    Pass,
    /// Output diverges from the pinned reference.
    Regression,
    /// The manifest and the tree disagree (graph identity
    /// or coverage recomputation).
    Drift,
    /// The entry has no pinned reference yet.
    Unpinned,
    /// The entry could not be rendered or read.
    Error,
}

impl Verdict {
    /// The report spelling of the verdict.
    pub fn label(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Regression => "REGRESSION",
            Self::Drift => "DRIFT",
            Self::Unpinned => "UNPINNED",
            Self::Error => "ERROR",
        }
    }
}

/// The outcome of one `corpus check` run.
#[derive(Debug, Clone)]
pub struct CheckReport {
    /// Per-entry verdicts, in manifest order.
    pub entries: Vec<EntryVerdict>,
    /// Implemented classes no entry covers, by name.
    pub coverage_missing: Vec<String>,
    /// Covered classes the tree no longer implements,
    /// as (entry, class) pairs.
    pub coverage_drift: Vec<(String, String)>,
}

impl CheckReport {
    /// The gate passes exactly when every entry passes
    /// and coverage is complete with no drift.
    pub fn passed(&self) -> bool {
        self.entries.iter().all(|e| e.verdict == Verdict::Pass)
            && self.coverage_missing.is_empty()
            && self.coverage_drift.is_empty()
    }
}

/// One entry's outcome in a baseline run.
#[derive(Debug, Clone)]
pub struct BaselineLine {
    /// The entry name.
    pub name: String,
    /// The reference kind the measurement decided.
    pub kind: ReferenceKind,
    /// The previous reference, summarised (or "unpinned").
    pub old: String,
    /// The new reference, summarised.
    pub new: String,
}

fn parse_err(detail: impl Into<String>) -> GraphError {
    GraphError::Parse {
        what: "corpus manifest".into(),
        detail: detail.into(),
    }
}

impl CorpusManifest {
    /// Load and validate the manifest at
    /// `<corpus_dir>/corpus.toml`.
    ///
    /// # Errors
    /// Returns `graph io` when the file cannot be read
    /// and `graph parse` when it is oversized, malformed,
    /// or internally inconsistent (duplicate names,
    /// unsafe graph paths, a pin missing its evidence).
    pub fn load(corpus_dir: &Path) -> Result<CorpusManifest> {
        let path = corpus_dir.join("corpus.toml");
        let meta =
            std::fs::metadata(&path).map_err(|e| crate::error::io_err("corpus manifest", &e))?;
        if meta.len() > MAX_MANIFEST_BYTES {
            return Err(parse_err(format!(
                "manifest is {} bytes, over the {MAX_MANIFEST_BYTES}-byte bound",
                meta.len()
            )));
        }
        let text = std::fs::read_to_string(&path)
            .map_err(|e| crate::error::io_err("corpus manifest", &e))?;
        let manifest: CorpusManifest = toml::from_str(&text)
            .map_err(|e| parse_err(format!("manifest does not parse: {e}")))?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Write the manifest back to `<corpus_dir>/corpus.toml`,
    /// atomically (temp file + rename in the same dir).
    ///
    /// # Errors
    /// Returns `registry` when serialisation fails and
    /// `graph io` on a write failure.
    pub fn save(&self, corpus_dir: &Path) -> Result<()> {
        let text = toml::to_string_pretty(self).map_err(|e| GraphError::Registry {
            artefact: String::new(),
            detail: format!("corpus manifest does not serialise: {e}"),
        })?;
        let tmp = corpus_dir.join("corpus.toml.tmp");
        std::fs::write(&tmp, text).map_err(|e| crate::error::io_err("corpus manifest", &e))?;
        std::fs::rename(&tmp, corpus_dir.join("corpus.toml"))
            .map_err(|e| crate::error::io_err("corpus manifest", &e))?;
        Ok(())
    }

    fn validate(&self) -> Result<()> {
        if self.version != MANIFEST_VERSION {
            return Err(parse_err(format!(
                "manifest version {} is not the supported {MANIFEST_VERSION}",
                self.version
            )));
        }
        if self.entry.len() > MAX_CORPUS_ENTRIES {
            return Err(parse_err(format!(
                "manifest has {} entries, over the {MAX_CORPUS_ENTRIES}-entry bound",
                self.entry.len()
            )));
        }
        let mut names = BTreeSet::new();
        for entry in &self.entry {
            if entry.name.is_empty() || !names.insert(entry.name.clone()) {
                return Err(parse_err(format!(
                    "entry name {:?} is empty or duplicated",
                    entry.name
                )));
            }
            validate_graph_path(entry)?;
            validate_pin(entry)?;
        }
        Ok(())
    }

    /// One entry by name.
    pub fn entry(&self, name: &str) -> Option<&CorpusEntry> {
        self.entry.iter().find(|e| e.name == name)
    }
}

/// A corpus graph path must stay inside the corpus dir:
/// relative, with no parent or root components.
fn validate_graph_path(entry: &CorpusEntry) -> Result<()> {
    let path = Path::new(&entry.graph);
    let unsafe_path = path.is_absolute()
        || path.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        });
    if unsafe_path {
        return Err(parse_err(format!(
            "entry {:?}: graph path {:?} escapes the corpus dir",
            entry.name, entry.graph
        )));
    }
    Ok(())
}

/// A pinned entry must carry the evidence its kind
/// claims; an unpinned entry is validated by absence.
fn validate_pin(entry: &CorpusEntry) -> Result<()> {
    let bad = |detail: String| parse_err(format!("entry {:?}: {detail}", entry.name));
    match entry.reference_kind {
        ReferenceKind::Sha256 => {
            let hash = entry
                .output_sha256
                .as_deref()
                .ok_or_else(|| bad("sha256 pin without output_sha256".into()))?;
            if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(bad(format!(
                    "output_sha256 {hash:?} is not a sha256 hex string"
                )));
            }
            let runs = entry
                .repeat_runs
                .ok_or_else(|| bad("sha256 pin without repeat_runs".into()))?;
            let identical = entry
                .identical_runs
                .ok_or_else(|| bad("sha256 pin without identical_runs".into()))?;
            if runs < MIN_BASELINE_RUNS || identical != runs {
                return Err(bad(format!(
                    "sha256 pin rests on {identical}/{runs} identical runs; \
                     a hash pin requires all of at least {MIN_BASELINE_RUNS} runs identical"
                )));
            }
        }
        ReferenceKind::StatsBand => {
            let stats = entry
                .stats
                .as_ref()
                .ok_or_else(|| bad("stats-band pin without stats".into()))?;
            for (label, band) in [("r", &stats.r), ("g", &stats.g), ("b", &stats.b)] {
                if band.mean_lo > band.mean_hi || band.std_lo > band.std_hi {
                    return Err(bad(format!("channel {label} band is inverted")));
                }
            }
            let runs = entry
                .repeat_runs
                .ok_or_else(|| bad("stats-band pin without repeat_runs".into()))?;
            if runs < MIN_BASELINE_RUNS {
                return Err(bad(format!(
                    "stats-band pin rests on {runs} runs, under the {MIN_BASELINE_RUNS}-run floor"
                )));
            }
        }
        ReferenceKind::Unpinned => {}
    }
    Ok(())
}

/// The op classes a graph exercises, sorted, unique.
pub fn graph_classes(graph: &Graph) -> Vec<String> {
    let mut classes: Vec<String> = graph.nodes.values().map(|n| n.class_type.clone()).collect();
    classes.sort();
    classes.dedup();
    classes
}

/// The graph's KSampler seed: the first KSampler node in
/// deterministic node order carrying a seed literal.
pub fn graph_seed(graph: &Graph) -> Option<u64> {
    for id in graph.ordered_ids() {
        let node = graph.node(id)?;
        if node.class_type == "KSampler" {
            return node.inputs.get("seed").and_then(serde_json::Value::as_u64);
        }
    }
    None
}

/// Implemented classes no entry covers, in registry
/// order — the coverage check's teeth.
pub fn coverage_missing(manifest: &CorpusManifest) -> Vec<String> {
    let covered: BTreeSet<&str> = manifest
        .entry
        .iter()
        .flat_map(|e| e.covers.iter().map(String::as_str))
        .collect();
    IMPLEMENTED_CLASSES
        .iter()
        .copied()
        .filter(|c| !covered.contains(c))
        .map(|c| c.to_string())
        .collect()
}

/// (entry, class) pairs where an entry claims a class
/// the tree no longer implements.
pub fn coverage_drift(manifest: &CorpusManifest) -> Vec<(String, String)> {
    let mut drift = Vec::new();
    for entry in &manifest.entry {
        for class in &entry.covers {
            if !IMPLEMENTED_CLASSES.contains(&class.as_str()) {
                drift.push((entry.name.clone(), class.clone()));
            }
        }
    }
    drift
}

/// Per-channel statistics of the PNG at `path`.
///
/// # Errors
/// Returns `graph io` on a read failure and
/// `graph parse` when the file is not a decodable image
/// or exceeds [`MAX_OUTPUT_PIXELS`].
pub fn image_stats(path: &Path) -> Result<ChannelStats> {
    let bytes = std::fs::read(path).map_err(|e| crate::error::io_err("corpus output", &e))?;
    let img = image::load_from_memory(&bytes).map_err(|e| GraphError::Parse {
        what: "corpus output".into(),
        detail: e.to_string(),
    })?;
    let rgb = img.to_rgb8();
    let pixels = u64::from(rgb.width()) * u64::from(rgb.height());
    if pixels > MAX_OUTPUT_PIXELS {
        return Err(GraphError::Parse {
            what: "corpus output".into(),
            detail: format!("{pixels} pixels, over the {MAX_OUTPUT_PIXELS}-pixel bound"),
        });
    }
    let raw = rgb.into_raw();
    let n = pixels as f64;
    let mut mean = [0.0f64; 3];
    for px in raw.chunks_exact(3) {
        for (c, v) in px.iter().enumerate() {
            mean[c] += f64::from(*v);
        }
    }
    for m in &mut mean {
        *m /= n;
    }
    let mut var = [0.0f64; 3];
    for px in raw.chunks_exact(3) {
        for (c, v) in px.iter().enumerate() {
            let d = f64::from(*v) - mean[c];
            var[c] += d * d;
        }
    }
    let mut std = [0.0f64; 3];
    for (c, v) in var.iter().enumerate() {
        std[c] = (v / n).sqrt();
    }
    Ok(ChannelStats { mean, std, pixels })
}

/// Derive bands from measured runs: each band is the
/// observed range widened by its own width on each side
/// — exactly as wide as the measured variance demands,
/// twice over, and no wider.
pub fn derive_bands(measured: &[ChannelStats]) -> BandSet {
    assert!(
        measured.len() >= MIN_BASELINE_RUNS,
        "bands derive from at least {MIN_BASELINE_RUNS} measured runs"
    );
    let channel = |c: usize| {
        let (mut mean_min, mut mean_max) = (f64::MAX, f64::MIN);
        let (mut std_min, mut std_max) = (f64::MAX, f64::MIN);
        for m in measured {
            mean_min = mean_min.min(m.mean[c]);
            mean_max = mean_max.max(m.mean[c]);
            std_min = std_min.min(m.std[c]);
            std_max = std_max.max(m.std[c]);
        }
        ChannelBand {
            mean_lo: mean_min - (mean_max - mean_min),
            mean_hi: mean_max + (mean_max - mean_min),
            std_lo: std_min - (std_max - std_min),
            std_hi: std_max + (std_max - std_min),
            measured_mean_min: mean_min,
            measured_mean_max: mean_max,
            measured_std_min: std_min,
            measured_std_max: std_max,
        }
    };
    BandSet {
        r: channel(0),
        g: channel(1),
        b: channel(2),
    }
}

/// The ways `stats` falls outside `bands`, stated
/// plainly (empty = within band on every measure).
pub fn stats_violations(stats: &ChannelStats, bands: &BandSet) -> Vec<String> {
    let mut out = Vec::new();
    for (c, (label, band)) in [("r", &bands.r), ("g", &bands.g), ("b", &bands.b)]
        .into_iter()
        .enumerate()
    {
        if stats.mean[c] < band.mean_lo || stats.mean[c] > band.mean_hi {
            out.push(format!(
                "channel {label} mean {:.4} outside [{:.4}, {:.4}]",
                stats.mean[c], band.mean_lo, band.mean_hi
            ));
        }
        if stats.std[c] < band.std_lo || stats.std[c] > band.std_hi {
            out.push(format!(
                "channel {label} std {:.4} outside [{:.4}, {:.4}]",
                stats.std[c], band.std_lo, band.std_hi
            ));
        }
    }
    out
}

/// Render one entry once through the executor into
/// `out_dir` and return the compared output's path. The
/// graph's identity is verified against the manifest
/// before anything renders — a drifted graph is a
/// `Drift`-class error naming the entry.
///
/// # Errors
/// Returns the executor's errors for a failed run, and
/// `graph parse` when the rendered output file is not
/// where the entry says it is.
pub fn render_entry(
    registry: &Registry,
    device: &Device,
    corpus_dir: &Path,
    entry: &CorpusEntry,
    out_dir: &Path,
) -> Result<PathBuf> {
    let graph_path = corpus_dir.join(&entry.graph);
    let text = std::fs::read_to_string(&graph_path)
        .map_err(|e| crate::error::io_err("corpus graph", &e))?;
    let graph = Graph::parse(&text)?;
    if graph.sha256 != entry.graph_sha256 {
        return Err(GraphError::Parse {
            what: "corpus graph".into(),
            detail: format!(
                "entry {:?}: graph identity {} does not match the manifest's {}",
                entry.name, graph.sha256, entry.graph_sha256
            ),
        });
    }
    let mut executor = Executor::new(registry, device.clone());
    let report = executor.run(&graph, out_dir)?;
    let output = out_dir.join(&entry.output_file);
    if !report.outputs.contains(&output) {
        return Err(GraphError::Parse {
            what: "corpus output".into(),
            detail: format!(
                "entry {:?}: run wrote {:?}, not the entry's output {:?}",
                entry.name, report.outputs, entry.output_file
            ),
        });
    }
    Ok(output)
}

/// Run the gate: render every entry, compare against its
/// pin, and check coverage. Never writes the manifest.
///
/// # Errors
/// Returns `graph io`/`graph parse` only when the
/// corpus itself cannot be read; per-entry failures are
/// verdicts in the report, not errors.
pub fn check(
    manifest: &CorpusManifest,
    corpus_dir: &Path,
    registry: &Registry,
    device: &Device,
    out_root: &Path,
) -> Result<CheckReport> {
    let mut verdicts = Vec::new();
    for entry in &manifest.entry {
        verdicts.push(check_entry(entry, corpus_dir, registry, device, out_root));
    }
    Ok(CheckReport {
        entries: verdicts,
        coverage_missing: coverage_missing(manifest),
        coverage_drift: coverage_drift(manifest),
    })
}

fn check_entry(
    entry: &CorpusEntry,
    corpus_dir: &Path,
    registry: &Registry,
    device: &Device,
    out_root: &Path,
) -> EntryVerdict {
    let verdict = |verdict: Verdict, detail: String| EntryVerdict {
        name: entry.name.clone(),
        verdict,
        detail,
    };
    // Drift first: the graph the manifest describes must
    // be the graph in the tree, exercising the classes
    // the manifest claims.
    let graph_path = corpus_dir.join(&entry.graph);
    let text = match std::fs::read_to_string(&graph_path) {
        Ok(t) => t,
        Err(e) => return verdict(Verdict::Error, format!("graph unreadable: {e}")),
    };
    let graph = match Graph::parse(&text) {
        Ok(g) => g,
        Err(e) => return verdict(Verdict::Error, format!("graph unparseable: {e}")),
    };
    if graph.sha256 != entry.graph_sha256 {
        return verdict(
            Verdict::Drift,
            format!(
                "graph identity {} != manifest {}",
                graph.sha256, entry.graph_sha256
            ),
        );
    }
    let classes = graph_classes(&graph);
    if classes != entry.covers {
        return verdict(
            Verdict::Drift,
            format!(
                "graph exercises {classes:?}, manifest claims {:?}",
                entry.covers
            ),
        );
    }
    if entry.reference_kind == ReferenceKind::Unpinned {
        return verdict(
            Verdict::Unpinned,
            "no reference pinned; run corpus baseline".into(),
        );
    }
    let out_dir = out_root.join(&entry.name);
    let output = match render_entry(registry, device, corpus_dir, entry, &out_dir) {
        Ok(p) => p,
        Err(e) => return verdict(Verdict::Error, format!("render failed: {e}")),
    };
    match entry.reference_kind {
        ReferenceKind::Sha256 => {
            let want = entry.output_sha256.as_deref().unwrap_or_default();
            match sha256_file(&output) {
                Ok(got) if got == want => {
                    verdict(Verdict::Pass, format!("sha256 {got} matches the pin"))
                }
                Ok(got) => verdict(
                    Verdict::Regression,
                    format!("sha256 {got} != pinned {want}"),
                ),
                Err(e) => verdict(Verdict::Error, format!("output unhashable: {e}")),
            }
        }
        ReferenceKind::StatsBand => {
            let bands = entry.stats.as_ref().expect("validated manifest");
            match image_stats(&output) {
                Ok(stats) => {
                    let violations = stats_violations(&stats, bands);
                    if violations.is_empty() {
                        verdict(
                            Verdict::Pass,
                            format!(
                                "channel means ({:.3}, {:.3}, {:.3}) within bands",
                                stats.mean[0], stats.mean[1], stats.mean[2]
                            ),
                        )
                    } else {
                        verdict(Verdict::Regression, violations.join("; "))
                    }
                }
                Err(e) => verdict(Verdict::Error, format!("output unreadable: {e}")),
            }
        }
        ReferenceKind::Unpinned => unreachable!("unpinned returned above"),
    }
}

/// Pin (or re-pin) references by measurement: render
/// each target entry `runs` times, decide the kind by
/// the measurement rule, and write the manifest back
/// with the evidence, the reason, and the date. This is
/// the only path that writes references.
///
/// Targets are the named entry, or every `unpinned`
/// entry when `only` is `None`.
///
/// # Errors
/// Returns `graph parse` when the reason is empty, the
/// named entry does not exist, or there is nothing to
/// baseline; render and save errors propagate.
#[allow(clippy::too_many_arguments)]
pub fn baseline(
    manifest: &mut CorpusManifest,
    corpus_dir: &Path,
    registry: &Registry,
    device: &Device,
    scratch_root: &Path,
    only: Option<&str>,
    runs: usize,
    reason: &str,
    date: &str,
) -> Result<Vec<BaselineLine>> {
    if reason.trim().is_empty() {
        return Err(parse_err("a baseline requires a recorded reason"));
    }
    if !(MIN_BASELINE_RUNS..=MAX_BASELINE_RUNS).contains(&runs) {
        return Err(parse_err(format!(
            "runs {runs} outside the {MIN_BASELINE_RUNS}..={MAX_BASELINE_RUNS} bound"
        )));
    }
    let targets: Vec<String> = match only {
        Some(name) => {
            if manifest.entry(name).is_none() {
                return Err(parse_err(format!("no corpus entry named {name:?}")));
            }
            vec![name.to_string()]
        }
        None => manifest
            .entry
            .iter()
            .filter(|e| e.reference_kind == ReferenceKind::Unpinned)
            .map(|e| e.name.clone())
            .collect(),
    };
    if targets.is_empty() {
        return Err(parse_err(
            "nothing to baseline: no unpinned entries and no entry named",
        ));
    }
    let mut lines = Vec::new();
    for name in &targets {
        let line = baseline_one(
            manifest,
            corpus_dir,
            registry,
            device,
            scratch_root,
            name,
            runs,
            reason,
            date,
        )?;
        lines.push(line);
    }
    manifest.save(corpus_dir)?;
    Ok(lines)
}

#[allow(clippy::too_many_arguments)]
fn baseline_one(
    manifest: &mut CorpusManifest,
    corpus_dir: &Path,
    registry: &Registry,
    device: &Device,
    scratch_root: &Path,
    name: &str,
    runs: usize,
    reason: &str,
    date: &str,
) -> Result<BaselineLine> {
    let entry = manifest
        .entry(name)
        .expect("target collected from the manifest")
        .clone();
    let old = summarise(&entry);
    let mut hashes: Vec<String> = Vec::new();
    let mut measured: Vec<ChannelStats> = Vec::new();
    for run in 0..runs {
        let out_dir = scratch_root.join(&entry.name).join(format!("run-{run}"));
        let output = render_entry(registry, device, corpus_dir, &entry, &out_dir)?;
        hashes.push(sha256_file(&output)?);
        measured.push(image_stats(&output)?);
    }
    let first = hashes[0].clone();
    let identical = hashes.iter().filter(|h| **h == first).count();
    let modal = {
        let mut best = 0usize;
        for h in &hashes {
            best = best.max(hashes.iter().filter(|x| *x == h).count());
        }
        best
    };
    let graph_text = std::fs::read_to_string(corpus_dir.join(&entry.graph))
        .map_err(|e| crate::error::io_err("corpus graph", &e))?;
    let graph = Graph::parse(&graph_text)?;
    let target = manifest
        .entry
        .iter_mut()
        .find(|e| e.name == name)
        .expect("target collected from the manifest");
    target.graph_sha256 = graph.sha256.clone();
    target.covers = graph_classes(&graph);
    if let Some(seed) = graph_seed(&graph) {
        target.seed = seed;
    }
    target.repeat_runs = Some(runs);
    target.pinned_reason = Some(reason.to_string());
    target.pinned_date = Some(date.to_string());
    if identical == runs {
        target.reference_kind = ReferenceKind::Sha256;
        target.output_sha256 = Some(first);
        target.identical_runs = Some(runs);
        target.stats = None;
    } else {
        target.reference_kind = ReferenceKind::StatsBand;
        target.output_sha256 = None;
        target.identical_runs = Some(modal);
        target.stats = Some(derive_bands(&measured));
    }
    Ok(BaselineLine {
        name: name.to_string(),
        kind: target.reference_kind,
        old,
        new: summarise(target),
    })
}

fn summarise(entry: &CorpusEntry) -> String {
    match entry.reference_kind {
        ReferenceKind::Sha256 => format!(
            "sha256 {}",
            entry.output_sha256.as_deref().unwrap_or("<missing>")
        ),
        ReferenceKind::StatsBand => "stats-band".to_string(),
        ReferenceKind::Unpinned => "unpinned".to_string(),
    }
}

/// The civil date (year, month, day) for a count of days
/// since 1970-01-01 (Howard Hinnant's algorithm; the
/// caller owns the clock read).
pub fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    assert!(
        days_since_epoch >= 0,
        "dates before the epoch are out of scope"
    );
    let z = days_since_epoch + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let day = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let month = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    if month <= 2 {
        year += 1;
    }
    (year, month as u32, day as u32)
}
