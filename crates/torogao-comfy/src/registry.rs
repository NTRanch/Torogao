//! The workflow registry (DESIGN §2.2, C1 §6): hash-pinned
//! workflow definitions living in the torogao tree under
//! `workflows/comfy/`. A workflow's identity is the SHA-256
//! of its canonical graph bytes; a registered copy is
//! immutable; jobs reference workflows by hash only.
//!
//! [`Registry::load`] runs the registry lint — the
//! estate's route of record for the lint that began as
//! the Python `tools/lint_registry.py` (retired by the
//! 2026-12-28 Python-walk class-7 ruling, its verdicts
//! proven identical to this implementation's on the
//! registry corpus and planted-violation fixtures) —
//! over the whole tree: canonical form,
//! graph hashes against the index, the node allowlist and
//! banned-substring list (C1 §6.3), undeclared model
//! references, the D-1525 rules (iris unify-only, no
//! canvas-less Qwen origination, omni refused by
//! construction), and node-pack pins against the census.
//! A registry that fails lint does not load, and the driver
//! re-loads on the submit path, so a planted violation
//! refuses at submit time, not at some later audit.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use crate::{canonical_bytes, sha256_file, sha256_hex};

/// The registry failed its lint. The violations are named
/// in the lint's own vocabulary (`graph_hash_mismatch`,
/// `node_not_allowlisted`, `iris_checkpoint_role`, …) so a
/// refusal reads the same here as in the M1 tooling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryError {
    /// One string per violation: `kind: where: detail`.
    pub violations: Vec<String>,
}

impl std::fmt::Display for RegistryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "registry lint failed: {}", self.violations.join("; "))
    }
}

impl std::error::Error for RegistryError {}

/// The lint's summary counts, in the form the standalone
/// gate prints: how many graphs were checked, and how
/// many node types the allowlist carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LintSummary {
    /// Graphs the lint checked (registered graphs and
    /// their variants).
    pub graphs_checked: usize,
    /// Node types on the registry allowlist.
    pub allowlisted_types: usize,
}

/// Run the registry lint over the tree at `root` and
/// report its summary, without loading the registry.
/// This is the standalone gate (the `lint_registry`
/// binary); [`Registry::load`] runs the same lint as
/// part of loading.
pub fn lint_registry(root: &Path) -> Result<LintSummary, RegistryError> {
    let lint = Lint::new(root)?.run()?;
    Ok(LintSummary {
        graphs_checked: lint.graphs_checked,
        allowlisted_types: lint.allowed_types.len(),
    })
}

/// One named input a job may bind, from a workflow's
/// `workflow.toml` parameter schema (C1 §6.2: parameters
/// are data, bound by the declaration, never edited into
/// the graph).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ParameterSchema {
    /// The parameter's name in a declaration.
    pub name: String,
    /// The graph node id the binding lands on.
    pub node: String,
    /// The node's input key the binding sets.
    pub input: String,
    /// The binding kind: `canvas` / `design_view` (artefact
    /// references, bound by hash), `int`, `text`, `string`,
    /// `enum`.
    pub kind: String,
    /// Whether a declaration must bind this parameter.
    #[serde(default)]
    pub required: bool,
}

impl ParameterSchema {
    /// Whether this parameter binds an artefact by hash
    /// (a `{sha256, path}` object) rather than a scalar.
    pub fn is_artefact(&self) -> bool {
        matches!(self.kind.as_str(), "canvas" | "design_view")
    }
}

/// A model artefact a workflow is declared to touch, with
/// its hash — the registry form of C1 §5: a graph may bind
/// only files its workflow declares here, by hash.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ArtefactDecl {
    /// The artefact's role (checkpoint, vae, lora, …).
    pub role: String,
    /// The file name the graph binds.
    pub file: String,
    /// The SHA-256 of the file's bytes.
    pub sha256: String,
    /// The file's size in bytes.
    #[serde(default)]
    pub bytes: u64,
    /// Where the file lives (estate path, `~/`-relative or
    /// absolute).
    #[serde(default)]
    pub path: String,
}

/// A node-pack pin from a workflow's `nodes.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PackPin {
    /// The pack's name (its directory under `custom_nodes/`).
    pub name: String,
    /// The SHA-256 of the pack's manifest (C1 §5.3).
    pub manifest_sha256: String,
}

/// A registered workflow (or one registered variant graph),
/// keyed in the registry by its graph hash.
#[derive(Debug, Clone, PartialEq)]
pub struct RegisteredWorkflow {
    /// The workflow's registry name (the parent workflow's
    /// name for a variant graph).
    pub name: String,
    /// The variant's name, when this entry is a variant.
    pub variant: Option<String>,
    /// The registry version string.
    pub version: String,
    /// `production` or `evidence` (evidence graphs are
    /// registered for identity, never for submission).
    pub class: String,
    /// The lane the workflow is registered under.
    pub lane: String,
    /// The workflow's directory inside the registry tree.
    pub dir: PathBuf,
    /// The graph file's path relative to `dir`.
    pub graph_rel: String,
    /// The graph's SHA-256 — its identity.
    pub graph_sha256: String,
    /// The parsed registered copy. This is what runs.
    pub graph: Value,
    /// Whether jobs must bind a canvas artefact (the Qwen
    /// edit stack always does; DESIGN §2.5).
    pub requires_canvas: bool,
    /// The parameter schema jobs bind against.
    pub parameters: Vec<ParameterSchema>,
    /// The model artefacts the workflow may touch.
    pub artefacts: Vec<ArtefactDecl>,
    /// The node packs the workflow pins.
    pub packs: Vec<PackPin>,
}

/// The loaded, lint-clean registry.
#[derive(Debug, Clone)]
pub struct Registry {
    root: PathBuf,
    workflows: BTreeMap<String, RegisteredWorkflow>,
    packs: BTreeMap<String, String>,
}

impl Registry {
    /// Load the registry tree at `root` and lint it whole.
    /// Any violation — a hash that does not reproduce, a
    /// node off the allowlist, a D-1525 breach — fails the
    /// load with every violation named.
    pub fn load(root: &Path) -> Result<Self, RegistryError> {
        let lint = Lint::new(root)?.run()?;
        let Lint {
            workflows, packs, ..
        } = lint;
        Ok(Self {
            root: root.to_path_buf(),
            workflows,
            packs,
        })
    }

    /// The registry tree's root.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Look a workflow up by its graph hash — the only way
    /// jobs name workflows (C1 §6.1).
    pub fn lookup(&self, graph_sha256: &str) -> Option<&RegisteredWorkflow> {
        self.workflows.get(graph_sha256)
    }

    /// The census manifest hash for a node pack, if the
    /// pack is censused.
    pub fn pack_census(&self, name: &str) -> Option<&str> {
        self.packs.get(name).map(String::as_str)
    }

    /// Every registered graph hash (sorted; for records and
    /// standing-approval tooling).
    pub fn graph_hashes(&self) -> Vec<&str> {
        self.workflows.keys().map(String::as_str).collect()
    }

    /// Re-read a registered graph file from disk and return
    /// the SHA-256 of its raw bytes — the execution-time
    /// drift check (C1 §6.2): the file on disk must still
    /// be the registered copy the job approved.
    pub fn rehash_graph_file(&self, workflow: &RegisteredWorkflow) -> std::io::Result<String> {
        let (hash, _) = sha256_file(&workflow.dir.join(&workflow.graph_rel))?;
        Ok(hash)
    }
}

/// The SHA-256 of a node pack's manifest, in the driver's
/// C1 §5.3 construction: sorted lines of
/// `<relative path> <per-file SHA-256>` over every installed
/// file, `__pycache__` directories and `*.pyc` files
/// excluded, hashed as UTF-8 text. (The M1 census pins were
/// computed by a 2026-11-03 tool whose exact byte form is
/// not in the tree; this construction follows the form
/// `nodes.toml` documents in prose. The driver compares
/// live manifests against the baseline it records at
/// submit — a pack file that changes under a pinned job
/// changes this hash and refuses the job.)
pub fn pack_manifest_sha256(root: &Path) -> std::io::Result<String> {
    let mut files: Vec<PathBuf> = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(current) = stack.pop() {
        for entry in std::fs::read_dir(&current)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().is_some_and(|n| n == "__pycache__") {
                    continue;
                }
                stack.push(path);
            } else if !path.extension().is_some_and(|e| e == "pyc") {
                files.push(path);
            }
        }
    }
    let mut lines: Vec<String> = Vec::with_capacity(files.len());
    for path in files {
        let rel = path
            .strip_prefix(root)
            .expect("walked paths are under the pack root")
            .to_string_lossy()
            .replace('\\', "/");
        let (hash, _) = sha256_file(&path)?;
        lines.push(format!("{rel} {hash}"));
    }
    lines.sort();
    let mut text = lines.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    Ok(sha256_hex(text.as_bytes()))
}

// ---------------------------------------------------------------------------
// TOML shapes of the registry tree (M1's files, read-only).

#[derive(Deserialize)]
struct RegistryFile {
    #[serde(default)]
    workflow: Vec<WorkflowEntry>,
    #[serde(default)]
    pack: Vec<PackEntry>,
}

#[derive(Deserialize)]
struct WorkflowEntry {
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    class: String,
    dir: String,
    graph: Option<String>,
    graph_sha256: Option<String>,
    #[serde(default)]
    variants: Vec<VariantEntry>,
}

#[derive(Deserialize)]
struct VariantEntry {
    #[allow(dead_code)]
    name: String,
    file: String,
    sha256: String,
}

#[derive(Deserialize)]
struct PackEntry {
    name: String,
    manifest_sha256: String,
}

#[derive(Deserialize)]
struct MetaFile {
    #[serde(default)]
    #[allow(dead_code)]
    name: String,
    #[serde(default)]
    lane: String,
    #[serde(default)]
    class: String,
    graph_sha256: Option<String>,
    #[serde(default)]
    requires_canvas: bool,
    #[serde(default)]
    parameters: Vec<ParameterSchema>,
    #[serde(default)]
    artefacts: Vec<ArtefactDecl>,
    #[serde(default)]
    graphs: Vec<GraphEntry>,
}

#[derive(Deserialize)]
struct GraphEntry {
    file: String,
    sha256: String,
}

#[derive(Deserialize)]
struct NodesFile {
    #[serde(default)]
    packs: Vec<PackPin>,
}

#[derive(Deserialize)]
struct AllowlistFile {
    banned: BannedSection,
    #[serde(default)]
    node_types: Vec<NodeTypeEntry>,
    iris: HashSection,
    qwen_stack: HashSection,
    omni: HashSection,
}

#[derive(Deserialize)]
struct BannedSection {
    substrings: Vec<String>,
}

#[derive(Deserialize)]
struct NodeTypeEntry {
    name: String,
}

#[derive(Deserialize, Default)]
struct HashSection {
    #[serde(default)]
    files: Vec<String>,
    #[serde(default)]
    sha256: Vec<String>,
}

// ---------------------------------------------------------------------------
// The lint. The route of record since the Python original
// (tools/lint_registry.py + registry_lib.py) was retired
// by the 2026-12-28 class-7 ruling: same checks, same
// violation names, same order of discovery.

struct Lint {
    root: PathBuf,
    violations: Vec<String>,
    graphs_checked: usize,
    allowed_types: BTreeSet<String>,
    banned: Vec<String>,
    iris_files: BTreeSet<String>,
    iris_hashes: BTreeSet<String>,
    qwen_files: BTreeSet<String>,
    qwen_hashes: BTreeSet<String>,
    omni_files: BTreeSet<String>,
    omni_hashes: BTreeSet<String>,
    workflows: BTreeMap<String, RegisteredWorkflow>,
    packs: BTreeMap<String, String>,
}

impl Lint {
    fn new(root: &Path) -> Result<Self, RegistryError> {
        let read = |rel: &str| -> Result<String, RegistryError> {
            std::fs::read_to_string(root.join(rel)).map_err(|e| RegistryError {
                violations: vec![format!("registry_unreadable: {rel}: {e}")],
            })
        };
        let allow: AllowlistFile =
            toml::from_str(&read("tools/allowlist.toml")?).map_err(|e| RegistryError {
                violations: vec![format!("registry_unreadable: tools/allowlist.toml: {e}")],
            })?;
        Ok(Self {
            root: root.to_path_buf(),
            violations: Vec::new(),
            graphs_checked: 0,
            allowed_types: allow.node_types.into_iter().map(|n| n.name).collect(),
            banned: allow
                .banned
                .substrings
                .iter()
                .map(|s| s.to_ascii_lowercase())
                .collect(),
            iris_files: allow.iris.files.into_iter().collect(),
            iris_hashes: allow.iris.sha256.into_iter().collect(),
            qwen_files: allow.qwen_stack.files.into_iter().collect(),
            qwen_hashes: allow.qwen_stack.sha256.into_iter().collect(),
            omni_files: allow.omni.files.into_iter().collect(),
            omni_hashes: allow.omni.sha256.into_iter().collect(),
            workflows: BTreeMap::new(),
            packs: BTreeMap::new(),
        })
    }

    fn fail(&mut self, kind: &str, where_: &str, detail: &str) {
        self.violations.push(format!("{kind}: {where_}: {detail}"));
    }

    fn read_toml<T: for<'de> Deserialize<'de>>(&mut self, path: &Path, where_: &str) -> Option<T> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) => {
                self.fail("registry_unreadable", where_, &e.to_string());
                return None;
            }
        };
        match toml::from_str(&text) {
            Ok(parsed) => Some(parsed),
            Err(e) => {
                self.fail("registry_unreadable", where_, &e.to_string());
                None
            }
        }
    }

    fn run(mut self) -> Result<Self, RegistryError> {
        let registry: RegistryFile = match self.read_toml(&self.root.join("REGISTRY.toml"), ".") {
            Some(parsed) => parsed,
            None => {
                return Err(RegistryError {
                    violations: self.violations,
                });
            }
        };
        for pack in &registry.pack {
            self.packs
                .insert(pack.name.clone(), pack.manifest_sha256.clone());
        }
        for entry in &registry.workflow {
            self.check_workflow(entry);
        }
        if self.violations.is_empty() {
            Ok(self)
        } else {
            Err(RegistryError {
                violations: self.violations,
            })
        }
    }

    fn check_workflow(&mut self, entry: &WorkflowEntry) {
        let dir = self.root.join(&entry.dir);
        let meta: MetaFile = match self.read_toml(&dir.join("workflow.toml"), &entry.dir) {
            Some(meta) => meta,
            None => return,
        };
        let nodes: NodesFile = match self.read_toml(&dir.join("nodes.toml"), &entry.dir) {
            Some(nodes) => nodes,
            None => return,
        };
        for pin in &nodes.packs {
            match self.packs.get(&pin.name) {
                None => self.fail(
                    "pack_not_censused",
                    &entry.name,
                    &format!(
                        "nodes.toml pins {}, absent from the REGISTRY pack census",
                        pin.name
                    ),
                ),
                Some(census) if *census != pin.manifest_sha256 => self.fail(
                    "pack_pin_mismatch",
                    &entry.name,
                    &format!("nodes.toml pin for {} != census pin", pin.name),
                ),
                _ => {}
            }
        }
        let declared_files: BTreeSet<&str> =
            meta.artefacts.iter().map(|a| a.file.as_str()).collect();
        let declared_hashes: BTreeSet<&str> =
            meta.artefacts.iter().map(|a| a.sha256.as_str()).collect();
        // The fourth element marks the one entry the
        // workflow.toml cross-check binds to: the main
        // graph of a registry-entry-form workflow.
        // Variant graphs and meta-listed graphs are not
        // bound by workflow.toml's graph_sha256 (the
        // Python lint's exact semantics).
        let mut graphs: Vec<(String, String, Option<String>, bool)> = Vec::new();
        if let (Some(graph), Some(hash)) = (&entry.graph, &entry.graph_sha256) {
            graphs.push((graph.clone(), hash.clone(), None, true));
            for variant in &entry.variants {
                graphs.push((
                    variant.file.clone(),
                    variant.sha256.clone(),
                    Some(variant.name.clone()),
                    false,
                ));
            }
        } else {
            for graph in &meta.graphs {
                graphs.push((graph.file.clone(), graph.sha256.clone(), None, false));
            }
        }
        for (rel, want_hash, variant, check_meta) in graphs {
            self.check_graph(
                entry,
                &meta,
                &nodes,
                &dir,
                &rel,
                &want_hash,
                variant,
                check_meta,
                &declared_files,
                &declared_hashes,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn check_graph(
        &mut self,
        entry: &WorkflowEntry,
        meta: &MetaFile,
        nodes: &NodesFile,
        dir: &Path,
        rel: &str,
        want_hash: &str,
        variant: Option<String>,
        check_meta: bool,
        declared_files: &BTreeSet<&str>,
        declared_hashes: &BTreeSet<&str>,
    ) {
        self.graphs_checked += 1;
        let where_ = format!("{}/{rel}", entry.dir);
        let raw = match std::fs::read(dir.join(rel)) {
            Ok(raw) => raw,
            Err(e) => {
                self.fail("registry_unreadable", &where_, &e.to_string());
                return;
            }
        };
        let got = sha256_hex(&raw);
        if got != want_hash {
            self.fail(
                "graph_hash_mismatch",
                &where_,
                &format!("sha256 {got} != REGISTRY.toml {want_hash}"),
            );
        }
        if check_meta && meta.graph_sha256.as_deref() != Some(want_hash) {
            self.fail(
                "graph_hash_mismatch",
                &where_,
                "workflow.toml graph_sha256 != REGISTRY.toml",
            );
        }
        let graph: Value = match serde_json::from_slice(&raw) {
            Ok(graph) => graph,
            Err(e) => {
                self.fail("graph_not_canonical", &where_, &format!("not JSON: {e}"));
                return;
            }
        };
        if canonical_bytes(&graph) != raw {
            self.fail(
                "graph_not_canonical",
                &where_,
                "stored bytes are not the canonical serialisation",
            );
        }
        self.check_nodes(meta, &graph, &raw, &where_, declared_files, declared_hashes);
        {
            self.workflows.insert(
                want_hash.to_string(),
                RegisteredWorkflow {
                    name: entry.name.clone(),
                    variant,
                    version: entry.version.clone(),
                    class: if entry.class.is_empty() {
                        meta.class.clone()
                    } else {
                        entry.class.clone()
                    },
                    lane: meta.lane.clone(),
                    dir: dir.to_path_buf(),
                    graph_rel: rel.to_string(),
                    graph_sha256: want_hash.to_string(),
                    graph,
                    requires_canvas: meta.requires_canvas,
                    parameters: meta.parameters.clone(),
                    artefacts: meta.artefacts.clone(),
                    packs: nodes.packs.clone(),
                },
            );
        }
    }

    fn check_nodes(
        &mut self,
        meta: &MetaFile,
        graph: &Value,
        raw: &[u8],
        where_: &str,
        declared_files: &BTreeSet<&str>,
        declared_hashes: &BTreeSet<&str>,
    ) {
        let Some(map) = graph.as_object() else {
            self.fail("graph_not_canonical", where_, "graph is not a node map");
            return;
        };
        let nodes = ordered_nodes(map, raw);
        for (nid, node) in &nodes {
            let Some(class_type) = node.get("class_type").and_then(Value::as_str) else {
                continue;
            };
            let lowered = class_type.to_ascii_lowercase();
            if self.banned.iter().any(|b| lowered.contains(b.as_str())) {
                self.fail(
                    "node_banned",
                    where_,
                    &format!("node {nid} class_type {class_type} matches the banned list"),
                );
            } else if !self.allowed_types.contains(class_type) {
                self.fail(
                    "node_not_allowlisted",
                    where_,
                    &format!("node {nid} class_type {class_type} is not on the allowlist"),
                );
            }
        }
        let mut binds_qwen = false;
        for (nid, class_type, key, fname) in model_refs(&nodes) {
            if !declared_files.contains(fname.as_str()) {
                self.fail(
                    "undeclared_model_reference",
                    where_,
                    &format!(
                        "node {nid} ({class_type}) binds {fname}, not declared as a \
                         hashed artefact in workflow.toml"
                    ),
                );
            }
            if self.iris_files.contains(&fname) {
                if key == "ckpt_name" || key == "unet_name" {
                    self.fail(
                        "iris_checkpoint_role",
                        where_,
                        &format!(
                            "node {nid} ({class_type}) binds iris ({fname}) as {key} — \
                             D-1525: iris is unify-only"
                        ),
                    );
                } else if key != "lora_name" {
                    self.fail(
                        "iris_forbidden_role",
                        where_,
                        &format!(
                            "node {nid} ({class_type}) binds iris ({fname}) as {key} — \
                             only a lora_name binding is allowed"
                        ),
                    );
                }
            }
            if self.omni_files.contains(&fname) {
                self.fail(
                    "omni_binding_refused",
                    where_,
                    &format!(
                        "node {nid} ({class_type}) binds the omni adapter ({fname}) — \
                         it has no binding in this registry"
                    ),
                );
            }
            if self.qwen_files.contains(&fname) {
                binds_qwen = true;
            }
        }
        if declared_hashes
            .iter()
            .any(|h| self.iris_hashes.contains(*h))
        {
            for artefact in &meta.artefacts {
                if self.iris_hashes.contains(&artefact.sha256) && !artefact.role.starts_with("lora")
                {
                    self.fail(
                        "iris_checkpoint_role",
                        where_,
                        &format!(
                            "workflow.toml declares the iris artefact with role {}",
                            artefact.role
                        ),
                    );
                }
            }
        }
        if declared_hashes
            .iter()
            .any(|h| self.omni_hashes.contains(*h))
        {
            self.fail(
                "omni_binding_refused",
                where_,
                "workflow.toml declares the omni adapter as an artefact",
            );
        }
        if binds_qwen
            || declared_hashes
                .iter()
                .any(|h| self.qwen_hashes.contains(*h))
        {
            let has_load = nodes
                .iter()
                .any(|(_, n)| n.get("class_type").and_then(Value::as_str) == Some("LoadImage"));
            let has_canvas_param = meta
                .parameters
                .iter()
                .any(|p| p.kind == "canvas" && p.required);
            if !(meta.requires_canvas && has_load && has_canvas_param) {
                self.fail(
                    "qwen_canvas_missing",
                    where_,
                    "graph binds the Qwen edit stack without a required canvas \
                     (requires_canvas / LoadImage / canvas parameter) — canvas-less \
                     origination is refused (DESIGN 2.5)",
                );
            }
        }
    }
}

/// Every model-file reference in a graph: `(node id,
/// class_type, input key, filename)` for string inputs
/// whose value ends in a model extension — the walk the
/// lint's D-1525 and undeclared-reference checks run over.
fn model_refs(nodes: &[(&String, &Value)]) -> Vec<(String, String, String, String)> {
    const MODEL_EXTS: [&str; 5] = [".safetensors", ".pth", ".ckpt", ".gguf", ".sft"];
    let mut refs = Vec::new();
    for &(nid, node) in nodes {
        let class_type = node
            .get("class_type")
            .and_then(Value::as_str)
            .unwrap_or("?")
            .to_string();
        let Some(inputs) = node.get("inputs").and_then(Value::as_object) else {
            continue;
        };
        for (key, value) in inputs {
            let Some(text) = value.as_str() else { continue };
            if MODEL_EXTS
                .iter()
                .any(|ext| text.to_ascii_lowercase().ends_with(ext))
            {
                refs.push((
                    nid.clone(),
                    class_type.clone(),
                    key.clone(),
                    text.to_string(),
                ));
            }
        }
    }
    refs
}

/// A graph's nodes in document order: the order the
/// graph's top-level keys appear in its raw bytes.
/// serde_json's map in this build is key-sorted, but
/// the lint's discovery order is the document's (the
/// Python lint iterates the parsed graph in file
/// order) — on a canonical graph the two orders are
/// the same; on a non-canonical one the violations
/// must still be discovered in document order. A
/// duplicate key keeps its first position (the parsed
/// map holds its last value), as in Python.
fn ordered_nodes<'a>(
    map: &'a serde_json::Map<String, Value>,
    raw: &[u8],
) -> Vec<(&'a String, &'a Value)> {
    let mut pairs: Vec<(&String, &Value)> = Vec::with_capacity(map.len());
    let mut seen: Vec<&String> = Vec::with_capacity(map.len());
    for key in top_level_key_order(raw) {
        if let Some((stored_key, node)) = map.get_key_value(&key) {
            if !seen.contains(&stored_key) {
                seen.push(stored_key);
                pairs.push((stored_key, node));
            }
        }
    }
    // Any key the scan missed — impossible for bytes
    // that parsed as this object — keeps its sorted
    // place at the end rather than dropping out of
    // the lint.
    for (key, node) in map {
        if !seen.contains(&key) {
            pairs.push((key, node));
        }
    }
    pairs
}

/// The top-level keys of a JSON object, in document
/// order, recovered by scanning the raw bytes. The
/// input is bytes that already parsed as JSON, so the
/// scan needs no error channel: a key token is decoded
/// by serde_json itself, and value spans are skipped
/// by bracket depth.
fn top_level_key_order(raw: &[u8]) -> Vec<String> {
    let Ok(text) = std::str::from_utf8(raw) else {
        return Vec::new();
    };
    let bytes = text.as_bytes();
    let mut keys = Vec::new();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= bytes.len() || bytes[i] != b'{' {
        return keys;
    }
    i += 1;
    loop {
        // Skip whitespace and the comma between members.
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] == b'}' {
            return keys;
        }
        if bytes[i] != b'"' {
            return keys;
        }
        let start = i;
        i = skip_json_string(bytes, i);
        if let Ok(key) = serde_json::from_str::<String>(&text[start..i]) {
            keys.push(key);
        }
        // Skip to the colon, then skip the value.
        while i < bytes.len() && bytes[i] != b':' {
            i += 1;
        }
        i += 1;
        i = skip_json_value(bytes, i);
    }
}

/// The index just past the JSON string token that
/// starts at `start` (a `"` byte), honouring backslash
/// escapes.
fn skip_json_string(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    i
}

/// The index just past the JSON value that starts at
/// or after `start`: a string token, a bracketed span
/// (skipped by depth), or a scalar run ending at the
/// next top-level comma or closing brace.
fn skip_json_value(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= bytes.len() {
        return i;
    }
    if bytes[i] == b'"' {
        return skip_json_string(bytes, i);
    }
    if bytes[i] == b'{' || bytes[i] == b'[' {
        let mut depth = 0usize;
        while i < bytes.len() {
            match bytes[i] {
                b'"' => i = skip_json_string(bytes, i),
                b'{' | b'[' => {
                    depth += 1;
                    i += 1;
                }
                b'}' | b']' => {
                    depth -= 1;
                    i += 1;
                    if depth == 0 {
                        return i;
                    }
                }
                _ => i += 1,
            }
        }
        return i;
    }
    while i < bytes.len() && bytes[i] != b',' && bytes[i] != b'}' {
        i += 1;
    }
    i
}
