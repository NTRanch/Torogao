//! The C1 driver: the lifecycle machine of record.
//!
//! One durable record per job, on disk, in the job's lane
//! storage (C1 §7): `<records_root>/<lane>/<job_hash>/
//! record.json`, rewritten atomically at every transition
//! (state revisions are appended, never rewritten). The
//! record IS the job — a driver that dies mid-execution
//! leaves the last durable state, and a fresh driver over
//! the same root recovers from it without re-executing a
//! retained round and without a second approval (C1 §7,
//! checklist item 15).
//!
//! Execution runs under instance custody (DESIGN §2.3):
//! the driver is the only launcher of ComfyUI, one
//! instance per route class on its pinned port, and every
//! artefact hash is re-verified against disk bytes at the
//! execution boundary, immediately before submission
//! (C1 §5.2) — the check that kills the dangling-symlink
//! class of fault.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::backend::Backend;
use crate::custody::{
    CustodyMode, InstanceHandle, Launcher, RouteClass, class_for_workflow, custody_plan,
};
use crate::declaration::{Declaration, Lane, job_hash, parse_declaration};
use crate::registry::{RegisteredWorkflow, Registry, pack_manifest_sha256};
use crate::{Refusal, RefusalKind, png_dimensions, refuse, sha256_file};

/// The driver's configuration: every path and budget it
/// honours, named at construction. No environment reads
/// hide inside the driver.
#[derive(Debug, Clone)]
pub struct DriverConfig {
    /// Records root; per-lane job dirs live under it.
    pub records_root: PathBuf,
    /// The estate home, for expanding `~/` artefact paths.
    pub home_dir: PathBuf,
    /// The ComfyUI clone the custody launcher spawns.
    pub comfy_home: PathBuf,
    /// The pinned model-paths config custody launches with.
    pub model_paths_config: PathBuf,
    /// Per-class runtime dirs live under this root.
    pub runtime_root: PathBuf,
    /// Installed node-pack roots by pack name, for
    /// execution-boundary manifest verification.
    pub pack_roots: Vec<(String, PathBuf)>,
    /// The usable model location verified fetches install
    /// into (quarantine is a sibling, never this dir).
    pub fetch_install_dir: PathBuf,
    /// Delay between history polls during a round.
    pub poll_interval: Duration,
    /// Total deadline for one round's polling.
    pub poll_deadline: Duration,
    /// Idle seconds after which [`Driver::stop_idle`]
    /// stops a custody instance.
    pub idle_stop_secs: u64,
}

impl DriverConfig {
    /// A configuration rooted at `records_root`, with the
    /// estate's primo layout for the rest (the clone under
    /// `home_dir`, the broker's 1800 s deadline law as the
    /// poll deadline).
    pub fn new(records_root: PathBuf, home_dir: PathBuf) -> Self {
        let comfy_home = home_dir.join("ComfyUI");
        Self {
            model_paths_config: comfy_home.join("extra_model_paths.yaml"),
            runtime_root: records_root.join("runtime"),
            fetch_install_dir: records_root.join("fetched-models"),
            comfy_home,
            records_root,
            home_dir,
            pack_roots: Vec::new(),
            poll_interval: Duration::from_millis(250),
            poll_deadline: Duration::from_secs(1800),
            idle_stop_secs: 600,
        }
    }
}

/// A per-job approval (C1 §2): it names the job hash, the
/// approver, and an expiry, and authorises exactly one
/// execution of exactly that job hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approval {
    /// The approving principal.
    pub approver: String,
    /// The job hash this approval was issued for.
    pub job_hash: String,
    /// Issue time (unix seconds).
    pub issued_unix: u64,
    /// Expiry (unix seconds); an expired approval approves
    /// nothing.
    pub expires_unix: u64,
}

/// A scoped standing approval (DESIGN §2.3): a lane's
/// commission, recorded as an approval naming workflow
/// hashes + requester + expiry. Anything outside a
/// standing scope needs a per-job approval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandingApproval {
    /// The approving principal (the Owner, or the
    /// commission that carries their authority).
    pub approver: String,
    /// The requester the scope covers.
    pub requester: String,
    /// The workflow graph hashes the scope covers.
    pub workflow_hashes: Vec<String>,
    /// Expiry (unix seconds).
    pub expires_unix: u64,
}

/// The job's lifecycle state (C1 §2). `Failed` is
/// recoverable; `Refused` and `Recorded` are terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    /// Validated and frozen; awaiting approval.
    Submitted,
    /// Approved; awaiting (or between) rounds.
    Approved,
    /// Executing, or between rounds with rounds retained.
    Executing,
    /// Terminal success: outputs frozen, record complete.
    Recorded,
    /// Terminal refusal, named in the record.
    Refused,
    /// A recoverable failure (e.g. `backend_unreachable`).
    Failed,
}

impl JobState {
    /// The record's name for the state.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Submitted => "submitted",
            Self::Approved => "approved",
            Self::Executing => "executing",
            Self::Recorded => "recorded",
            Self::Refused => "refused",
            Self::Failed => "failed",
        }
    }
}

/// One appended state revision: transitions are added,
/// never rewritten (C1 §7).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Revision {
    /// The state entered (or re-affirmed, for notes).
    pub state: String,
    /// When (unix seconds).
    pub unix: u64,
    /// The principal who caused it.
    pub principal: String,
    /// What happened, in bounded words.
    pub note: String,
}

/// An approval as recorded against a job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApprovalRecord {
    /// The approving principal.
    pub approver: String,
    /// The job hash approved.
    pub job_hash: String,
    /// Issue time (unix seconds).
    pub issued_unix: u64,
    /// Expiry (unix seconds).
    pub expires_unix: u64,
    /// Whether this was a standing approval's cover.
    pub standing: bool,
    /// Whether the approval has been consumed by an
    /// execution. A consumed approval approves nothing
    /// further; re-presenting it is `approval_replay`.
    pub consumed: bool,
}

/// One declared fetch, as it happened (C1 §7 fetch log).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FetchLogEntry {
    /// The declared source.
    pub source: String,
    /// The declared (expected) SHA-256.
    pub sha256: String,
    /// The SHA-256 of the bytes that arrived.
    pub actual_sha256: String,
    /// Bytes fetched.
    pub bytes: u64,
    /// The declared install name.
    pub dest_name: String,
    /// Whether the bytes were quarantined (hash mismatch)
    /// instead of installed.
    pub quarantined: bool,
}

/// One artefact check at the execution boundary (C1 §7
/// verification log).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VerificationEntry {
    /// What was checked (a role, `workflow`, a pack name,
    /// a canvas parameter).
    pub artefact: String,
    /// The expected SHA-256.
    pub expected: String,
    /// The SHA-256 found on disk.
    pub actual: String,
    /// Whether they matched.
    pub ok: bool,
}

/// One backend attempt. Attempts are not rounds: only an
/// attempt that retains outputs consumes the round budget
/// (C1 §7).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttemptRecord {
    /// The attempt number, from 1.
    pub attempt: u32,
    /// The round this attempt retained, if any.
    pub round: Option<u32>,
    /// The backend's prompt id, once submitted.
    pub prompt_id: Option<String>,
    /// Submission time (unix seconds).
    pub submitted_unix: u64,
    /// Completion time (unix seconds), when known.
    pub finished_unix: Option<u64>,
    /// The outcome, in bounded words.
    pub outcome: String,
}

/// One frozen output (C1 §7).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputRecord {
    /// Path relative to the job's record dir.
    pub path: String,
    /// The engine-side file name (display metadata).
    pub filename: String,
    /// The output kind (the history key it arrived under).
    pub kind: String,
    /// The SHA-256 of the frozen bytes.
    pub sha256: String,
    /// The frozen byte count.
    pub bytes: u64,
    /// Pixel width, for PNG outputs.
    pub width: Option<u32>,
    /// Pixel height, for PNG outputs.
    pub height: Option<u32>,
    /// The round that produced it.
    pub round: u32,
    /// The review mark, at most `candidate` (C1 §7).
    pub review: Option<String>,
    /// Whether finalisation published this output.
    pub finalised: bool,
}

/// A node pack's live manifest baseline, recorded at
/// submit so a change before execution is a changed job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackBaseline {
    /// The pack's name.
    pub name: String,
    /// The manifest SHA-256 at submit (driver form).
    pub manifest_sha256: String,
}

/// The finalisation act (C1 §7): a separate approver act
/// bound to the exact output hash.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FinalisationRecord {
    /// The round finalised.
    pub round: u32,
    /// The output SHA-256 finalised.
    pub output_sha256: String,
    /// The finalising principal.
    pub approver: String,
    /// When (unix seconds).
    pub unix: u64,
    /// Where the output was published.
    pub published_path: String,
}

/// The job record (C1 §7), verbatim on disk as JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobRecord {
    /// The job hash — the frozen declaration's hash.
    pub job_hash: String,
    /// The parent job hash, for a child job.
    pub parent_job_hash: Option<String>,
    /// The idempotency key the job was submitted under.
    pub idempotency_key: String,
    /// The lane (`sfw` / `nsfw`).
    pub lane: String,
    /// The requesting identity.
    pub requester: String,
    /// The workflow's graph hash.
    pub workflow_sha256: String,
    /// The workflow's registry name (for custody class).
    pub workflow_name: String,
    /// The declaration, verbatim as submitted.
    pub declaration: Value,
    /// The current lifecycle state.
    pub state: JobState,
    /// Every state revision, appended in order.
    pub revisions: Vec<Revision>,
    /// The approval of record, when one exists.
    pub approval: Option<ApprovalRecord>,
    /// The fetch log.
    pub fetch_log: Vec<FetchLogEntry>,
    /// The verification log.
    pub verification_log: Vec<VerificationEntry>,
    /// Every backend attempt.
    pub attempts: Vec<AttemptRecord>,
    /// Every retained output.
    pub outputs: Vec<OutputRecord>,
    /// Pack manifest baselines taken at submit.
    pub pack_baselines: Vec<PackBaseline>,
    /// The custody the execution ran under, when it ran.
    pub custody: Option<Value>,
    /// The finalisation act, when one happened.
    pub finalisation: Option<FinalisationRecord>,
    /// The terminal refusal/failure, when there is one.
    pub error: Option<String>,
}

impl JobRecord {
    /// Rounds retained so far (the highest round number
    /// among outputs; 0 when none).
    pub fn rounds_retained(&self) -> u32 {
        self.outputs.iter().map(|o| o.round).max().unwrap_or(0)
    }

    fn revise(&mut self, state: &str, unix: u64, principal: &str, note: impl Into<String>) {
        self.revisions.push(Revision {
            state: state.to_string(),
            unix,
            principal: principal.to_string(),
            note: note.into(),
        });
    }
}

/// What one `execute_round` call did.
#[derive(Debug, Clone, PartialEq)]
pub enum RoundReport {
    /// The round retained outputs.
    Retained {
        /// The round number (from 1).
        round: u32,
        /// The outputs frozen this round.
        outputs: Vec<OutputRecord>,
    },
    /// The backend failed the attempt; no round budget was
    /// consumed and the job may be attempted again.
    AttemptFailed {
        /// The backend's failure, in bounded words.
        message: String,
    },
}

/// A recovery reading of a job record (checklist item 15):
/// the last durable state and what may happen next —
/// computed from the record, never from memory.
#[derive(Debug, Clone, PartialEq)]
pub struct RecoveryReport {
    /// The recorded state.
    pub state: JobState,
    /// Rounds already retained (never re-executed).
    pub rounds_retained: u32,
    /// Attempts recorded.
    pub attempts: u32,
    /// Whether the approval was already consumed.
    pub approval_consumed: bool,
    /// The recoverable next actions, by name.
    pub next_actions: Vec<String>,
}

/// The fetch seam (C1 §4): who obtains a declared
/// artefact's bytes. Production uses [`LocalFetcher`]
/// (estate-local sources only — the contract is
/// local-only); the harness uses [`FakeFetcher`].
pub trait Fetcher {
    /// Fetch `source` to `dest`, refusing to write more
    /// than `bytes_max`; returns the byte count.
    fn fetch(&mut self, source: &str, dest: &Path, bytes_max: u64) -> Result<u64, String>;
}

/// The production fetcher: plain paths and `file://` URLs
/// only. Any other scheme is refused by name — there is
/// no network fetch under this contract (C1 §1.5, §4).
#[derive(Debug, Default)]
pub struct LocalFetcher;

impl Fetcher for LocalFetcher {
    fn fetch(&mut self, source: &str, dest: &Path, bytes_max: u64) -> Result<u64, String> {
        let path = if let Some(rest) = source.strip_prefix("file://") {
            rest
        } else if source.contains("://") {
            return Err(format!(
                "fetch source {source:?} is not estate-local: this contract is \
                 local-only (C1 1.5) and the fetcher holds no network route"
            ));
        } else {
            source
        };
        let mut input = std::fs::File::open(path)
            .map_err(|e| format!("cannot open fetch source {path}: {e}"))?;
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
        let mut output = std::fs::File::create(dest)
            .map_err(|e| format!("cannot create {}: {e}", dest.display()))?;
        use std::io::{Read, Write};
        let mut total: u64 = 0;
        let mut buffer = [0u8; 1 << 16];
        loop {
            let read = input
                .read(&mut buffer)
                .map_err(|e| format!("cannot read fetch source {path}: {e}"))?;
            if read == 0 {
                break;
            }
            total += read as u64;
            if total > bytes_max {
                let _ = std::fs::remove_file(dest);
                return Err(format!(
                    "fetch of {source:?} exceeded its declared ceiling of {bytes_max} bytes"
                ));
            }
            output
                .write_all(&buffer[..read])
                .map_err(|e| format!("cannot write {}: {e}", dest.display()))?;
        }
        Ok(total)
    }
}

/// The harness fetcher: serves byte strings keyed by
/// source, records every call.
#[derive(Debug, Default)]
pub struct FakeFetcher {
    /// Source → bytes it serves.
    pub files: std::collections::BTreeMap<String, Vec<u8>>,
    /// Every source fetched, in order.
    pub calls: Vec<String>,
}

impl Fetcher for FakeFetcher {
    fn fetch(&mut self, source: &str, dest: &Path, bytes_max: u64) -> Result<u64, String> {
        self.calls.push(source.to_string());
        let Some(bytes) = self.files.get(source).cloned() else {
            return Err(format!("fake fetcher holds no source {source:?}"));
        };
        if bytes.len() as u64 > bytes_max {
            return Err("fake fetch exceeds its declared ceiling".to_string());
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
        std::fs::write(dest, &bytes).map_err(|e| format!("cannot write: {e}"))?;
        Ok(bytes.len() as u64)
    }
}

/// Who makes backends, per route class. The broker's
/// factory builds an [`crate::backend::HttpBackend`] for
/// the class port (or the external endpoint); the harness
/// returns clones of one stub.
pub type BackendFactory = Box<dyn FnMut(RouteClass) -> Box<dyn Backend>>;

/// The C1 driver. Owns the registry it was built with
/// (re-loaded on every submit, so a registry edited
/// between construction and submission refuses at submit
/// time), the custody instances it launched, and the
/// standing approvals it was given. Job state lives on
/// disk, in the records — the driver is a reader/writer
/// of records, not their only home.
pub struct Driver {
    registry: Registry,
    config: DriverConfig,
    backend_factory: BackendFactory,
    launcher: Box<dyn Launcher>,
    fetcher: Box<dyn Fetcher>,
    custody_mode: CustodyMode,
    standing_approvals: Vec<StandingApproval>,
    instances: BTreeMap<RouteClass, (InstanceHandle, u64)>,
}

impl Driver {
    /// Build a driver over `registry` and `config`.
    /// Standing approvals persisted under the records root
    /// are re-loaded, so a restarted driver keeps its
    /// scopes.
    pub fn new(
        registry: Registry,
        config: DriverConfig,
        backend_factory: BackendFactory,
        launcher: Box<dyn Launcher>,
        fetcher: Box<dyn Fetcher>,
        custody_mode: CustodyMode,
    ) -> Self {
        let standing_approvals =
            load_json(&config.records_root.join("standing-approvals.json")).unwrap_or_default();
        Self {
            registry,
            config,
            backend_factory,
            launcher,
            fetcher,
            custody_mode,
            standing_approvals,
            instances: BTreeMap::new(),
        }
    }

    /// Record a scoped standing approval (DESIGN §2.3) and
    /// persist it under the records root.
    pub fn add_standing_approval(&mut self, approval: StandingApproval) {
        if !self.standing_approvals.contains(&approval) {
            self.standing_approvals.push(approval);
        }
        let _ = save_json(
            &self.config.records_root.join("standing-approvals.json"),
            &self.standing_approvals,
        );
    }

    /// The standing approvals in force.
    pub fn standing_approvals(&self) -> &[StandingApproval] {
        &self.standing_approvals
    }

    // ------------------------------------------------------------------
    // Submission (declared → submitted [→ approved]).

    /// Validate a declaration document, freeze it, and
    /// write its record. Returns the job hash. When a
    /// standing approval covers (requester, workflow), the
    /// job is approved in the same act — both transitions
    /// are recorded, none skipped. Resubmitting the same
    /// declaration under the same idempotency key returns
    /// the existing job; the same key with a different
    /// declaration is `idempotency_conflict`.
    pub fn submit(&mut self, body: &Value, now: u64) -> Result<String, Refusal> {
        // The registry is re-loaded on the submit path: a
        // planted lint violation refuses HERE, by name.
        let registry = Registry::load(self.registry.root()).map_err(|e| {
            let kind = if e
                .violations
                .iter()
                .any(|v| v.starts_with("node_not_allowlisted") || v.starts_with("node_banned"))
            {
                RefusalKind::NodeNotAllowlisted
            } else {
                RefusalKind::Validation
            };
            refuse(kind, e.to_string())
        })?;
        self.registry = registry;
        let declaration = parse_declaration(body)?;
        let workflow = self
            .registry
            .lookup(&declaration.workflow_sha256)
            .ok_or_else(|| {
                refuse(
                    RefusalKind::UnregisteredWorkflow,
                    format!(
                        "workflow {} has no immutable registered copy",
                        declaration.workflow_sha256
                    ),
                )
            })?
            .clone();
        if workflow.class != "production" {
            return Err(refuse(
                RefusalKind::Validation,
                format!(
                    "workflow {} is {}-class: registered for identity, not for \
                     production submission",
                    workflow.name, workflow.class
                ),
            ));
        }
        self.validate_against_workflow(&declaration, &workflow)?;
        let hash = job_hash(&declaration);
        let mut index = self.idempotency_index();
        if let Some(existing) = index.get(&declaration.idempotency_key) {
            if *existing == hash {
                return Ok(hash);
            }
            return Err(refuse(
                RefusalKind::IdempotencyConflict,
                format!(
                    "idempotency key {:?} already names job {existing}; a different \
                     declaration under the same key is refused",
                    declaration.idempotency_key
                ),
            ));
        }
        let mut record = JobRecord {
            job_hash: hash.clone(),
            parent_job_hash: declaration.parent.as_ref().map(|p| p.job_hash.clone()),
            idempotency_key: declaration.idempotency_key.clone(),
            lane: declaration.lane.name().to_string(),
            requester: declaration.requester.clone(),
            workflow_sha256: declaration.workflow_sha256.clone(),
            workflow_name: workflow.name.clone(),
            declaration: body.clone(),
            state: JobState::Submitted,
            revisions: Vec::new(),
            approval: None,
            fetch_log: Vec::new(),
            verification_log: Vec::new(),
            attempts: Vec::new(),
            outputs: Vec::new(),
            pack_baselines: self.pack_baselines(&declaration),
            custody: None,
            finalisation: None,
            error: None,
        };
        record.revise(
            "declared",
            now,
            &declaration.requester,
            "declaration assembled",
        );
        record.revise(
            "submitted",
            now,
            "torogao-comfy",
            "declaration validated and frozen",
        );
        if let Some(standing) = self
            .standing_approvals
            .iter()
            .find(|s| {
                s.requester == declaration.requester
                    && s.workflow_hashes.contains(&declaration.workflow_sha256)
                    && s.expires_unix > now
            })
            .cloned()
        {
            record.approval = Some(ApprovalRecord {
                approver: standing.approver.clone(),
                job_hash: hash.clone(),
                issued_unix: now,
                expires_unix: standing.expires_unix,
                standing: true,
                consumed: false,
            });
            record.state = JobState::Approved;
            record.revise(
                "approved",
                now,
                &standing.approver,
                "scoped standing approval (DESIGN 2.3)",
            );
        }
        self.save_record(&record)?;
        index.insert(declaration.idempotency_key.clone(), hash.clone());
        self.save_idempotency_index(&index);
        Ok(hash)
    }

    /// Semantic validation against the registered workflow:
    /// parameter schema binding, the artefact set, pack
    /// pins, parentage, and submit-time resolvability
    /// (checklist item 9: an unresolvable hash refuses at
    /// submission, not at run time).
    fn validate_against_workflow(
        &self,
        declaration: &Declaration,
        workflow: &RegisteredWorkflow,
    ) -> Result<(), Refusal> {
        let schema: BTreeMap<&str, &crate::registry::ParameterSchema> = workflow
            .parameters
            .iter()
            .map(|p| (p.name.as_str(), p))
            .collect();
        for name in declaration.parameters.keys() {
            if !schema.contains_key(name.as_str()) {
                return Err(refuse(
                    RefusalKind::Validation,
                    format!("parameter {name:?} is not in {}'s schema", workflow.name),
                ));
            }
        }
        for param in &workflow.parameters {
            let bound = declaration.parameters.get(&param.name);
            if param.required && bound.is_none() {
                return Err(refuse(
                    RefusalKind::UnboundParameter,
                    format!(
                        "workflow {} requires input {:?} (node {} input {:?}), \
                         which the declaration does not bind",
                        workflow.name, param.name, param.node, param.input
                    ),
                ));
            }
            if let Some(value) = bound {
                self.validate_binding(param, value)?;
            }
        }
        // The artefact set: the declaration names exactly
        // the artefacts the workflow declares, role for
        // role, hash for hash.
        let declared: BTreeMap<&str, &crate::registry::ArtefactDecl> = workflow
            .artefacts
            .iter()
            .map(|a| (a.sha256.as_str(), a))
            .collect();
        for model in &declaration.models {
            match declared.get(model.sha256.as_str()) {
                None => {
                    return Err(refuse(
                        RefusalKind::Validation,
                        format!(
                            "declaration names artefact {} (role {}) that workflow \
                             {} does not declare",
                            model.sha256, model.role, workflow.name
                        ),
                    ));
                }
                Some(artefact) if artefact.role != model.role => {
                    return Err(refuse(
                        RefusalKind::Validation,
                        format!(
                            "artefact {} is declared with role {} but the \
                             declaration names role {}",
                            model.sha256, artefact.role, model.role
                        ),
                    ));
                }
                _ => {}
            }
        }
        for artefact in &workflow.artefacts {
            if !declaration
                .models
                .iter()
                .any(|m| m.sha256 == artefact.sha256)
            {
                return Err(refuse(
                    RefusalKind::Validation,
                    format!(
                        "declaration does not name artefact {} ({}) that workflow \
                         {} binds — every model the workflow touches is named, \
                         by hash (C1 section 3)",
                        artefact.file, artefact.sha256, workflow.name
                    ),
                ));
            }
        }
        // Pack pins: the declaration's pins are the
        // registry's pins, exactly.
        let pins: BTreeMap<&str, &str> = workflow
            .packs
            .iter()
            .map(|p| (p.name.as_str(), p.manifest_sha256.as_str()))
            .collect();
        for pack in &declaration.node_packs {
            match pins.get(pack.name.as_str()) {
                None => {
                    return Err(refuse(
                        RefusalKind::Validation,
                        format!(
                            "declaration names node pack {:?} that workflow {} \
                             does not pin",
                            pack.name, workflow.name
                        ),
                    ));
                }
                Some(pin) if *pin != pack.manifest_sha256 => {
                    return Err(refuse(
                        RefusalKind::HashMismatch,
                        format!(
                            "node pack {}: declaration pins manifest {}, the \
                             registry pins {pin}",
                            pack.name, pack.manifest_sha256
                        ),
                    ));
                }
                _ => {}
            }
        }
        for pin in &workflow.packs {
            if !declaration.node_packs.iter().any(|p| p.name == pin.name) {
                return Err(refuse(
                    RefusalKind::Validation,
                    format!(
                        "declaration does not pin node pack {:?} that workflow {} \
                         requires",
                        pin.name, workflow.name
                    ),
                ));
            }
        }
        // Parentage: the parent record must exist, in this
        // lane, recorded, holding the named output.
        if let Some(parent) = &declaration.parent {
            let parent_record = self.find_record(&parent.job_hash).ok_or_else(|| {
                refuse(
                    RefusalKind::Validation,
                    format!("parent job {} has no record", parent.job_hash),
                )
            })?;
            if parent_record.lane != declaration.lane.name() {
                return Err(refuse(
                    RefusalKind::Validation,
                    "a child job names a parent in another lane: records never \
                     cross lanes (C1 section 9)",
                ));
            }
            if parent_record.state != JobState::Recorded {
                return Err(refuse(
                    RefusalKind::Validation,
                    format!(
                        "parent job {} is {}, not recorded",
                        parent.job_hash,
                        parent_record.state.name()
                    ),
                ));
            }
            if !parent_record
                .outputs
                .iter()
                .any(|o| o.sha256 == parent.output_sha256)
            {
                return Err(refuse(
                    RefusalKind::Validation,
                    format!(
                        "parent job {} holds no output {}",
                        parent.job_hash, parent.output_sha256
                    ),
                ));
            }
        }
        // Resolvability: every named artefact is either
        // covered by a declared fetch or present on disk.
        for model in &declaration.models {
            if declaration.fetches.iter().any(|f| f.sha256 == model.sha256) {
                continue;
            }
            if self.artefact_file(&model.sha256, workflow).is_none() {
                return Err(refuse(
                    RefusalKind::HashMismatch,
                    format!(
                        "unresolvable hash: artefact {} is not on disk and no \
                         declared fetch covers it — refused at submission, not \
                         discovered at run time",
                        model.sha256
                    ),
                ));
            }
        }
        // Artefact-kind parameters bind files that exist.
        for param in &workflow.parameters {
            if !param.is_artefact() {
                continue;
            }
            if let Some(value) = declaration.parameters.get(&param.name) {
                let path = value
                    .get("path")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !Path::new(path).exists() {
                    return Err(refuse(
                        RefusalKind::Validation,
                        format!(
                            "parameter {:?} binds artefact path {path:?}, which \
                             does not exist",
                            param.name
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    fn validate_binding(
        &self,
        param: &crate::registry::ParameterSchema,
        value: &Value,
    ) -> Result<(), Refusal> {
        let ok = match param.kind.as_str() {
            "canvas" | "design_view" => {
                value
                    .get("sha256")
                    .and_then(Value::as_str)
                    .is_some_and(crate::is_sha256_hex)
                    && value
                        .get("path")
                        .and_then(Value::as_str)
                        .is_some_and(|p| !p.is_empty())
            }
            "int" => value.is_i64() || value.is_u64(),
            "text" | "string" | "enum" => value.is_string(),
            _ => true,
        };
        if ok {
            Ok(())
        } else {
            Err(refuse(
                RefusalKind::Validation,
                format!(
                    "parameter {:?} (kind {}) is bound to a value of the wrong \
                     shape: {value}",
                    param.name, param.kind
                ),
            ))
        }
    }

    /// Live pack-manifest baselines for a declaration's
    /// packs whose install roots are configured.
    fn pack_baselines(&self, declaration: &Declaration) -> Vec<PackBaseline> {
        let mut out = Vec::new();
        for pack in &declaration.node_packs {
            if let Some((_, root)) = self
                .config
                .pack_roots
                .iter()
                .find(|(name, _)| *name == pack.name)
            {
                if let Ok(manifest) = pack_manifest_sha256(root) {
                    out.push(PackBaseline {
                        name: pack.name.clone(),
                        manifest_sha256: manifest,
                    });
                }
            }
        }
        out
    }

    // ------------------------------------------------------------------
    // Approval (submitted → approved).

    /// Present a per-job approval. An approval for another
    /// job hash, or one re-presented after consumption, is
    /// `approval_replay` — an approval-integrity event,
    /// logged as such (C1 §8).
    pub fn approve(
        &mut self,
        target_job_hash: &str,
        approval: Approval,
        now: u64,
    ) -> Result<(), Refusal> {
        let mut record = self.load_record(target_job_hash)?;
        if approval.job_hash != target_job_hash {
            self.log_integrity(&format!(
                "approval_replay: approval issued for {} presented for {target_job_hash}",
                approval.job_hash
            ));
            return Err(refuse(
                RefusalKind::ApprovalReplay,
                format!(
                    "approval was issued for job {} and is presented for job \
                     {target_job_hash}: approvals bind to exactly one job hash",
                    approval.job_hash
                ),
            ));
        }
        if record.approval.as_ref().is_some_and(|a| a.consumed) {
            self.log_integrity(&format!(
                "approval_replay: approval for {target_job_hash} re-presented after \
                 consumption"
            ));
            return Err(refuse(
                RefusalKind::ApprovalReplay,
                "this job's approval was already consumed by its execution; \
                 re-presenting it is an approval-integrity event",
            ));
        }
        if record.state != JobState::Submitted {
            return Err(refuse(
                RefusalKind::ApprovalReplay,
                format!(
                    "job {target_job_hash} is {}, not submitted: it cannot take \
                     a new approval",
                    record.state.name()
                ),
            ));
        }
        if approval.expires_unix <= now {
            return Err(refuse(
                RefusalKind::UnapprovedExecution,
                format!(
                    "approval for job {target_job_hash} expired at {} (now {now})",
                    approval.expires_unix
                ),
            ));
        }
        record.approval = Some(ApprovalRecord {
            approver: approval.approver.clone(),
            job_hash: approval.job_hash,
            issued_unix: approval.issued_unix,
            expires_unix: approval.expires_unix,
            standing: false,
            consumed: false,
        });
        record.state = JobState::Approved;
        record.revise("approved", now, &approval.approver, "per-job approval");
        self.save_record(&record)?;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Execution (approved → executing → recorded), review,
// finalisation, recovery. A second impl block for the
// same driver.

impl Driver {
    /// Run one round of an approved job: run the declared
    /// fetches, re-verify every artefact at the execution
    /// boundary, ensure custody, submit the bound graph,
    /// poll to a terminal state, and freeze the outputs
    /// into the job's record dir. A backend failure is an
    /// attempt — it consumes no round budget. Terminal
    /// refusals are recorded and returned in the C1 §8
    /// vocabulary.
    pub fn execute_round(
        &mut self,
        target_job_hash: &str,
        now: u64,
    ) -> Result<RoundReport, Refusal> {
        let mut record = self.load_record(target_job_hash)?;
        let declaration = parse_declaration(&record.declaration)?;
        match record.state {
            JobState::Submitted | JobState::Recorded | JobState::Refused => {
                return Err(refuse(
                    RefusalKind::UnapprovedExecution,
                    format!(
                        "job {target_job_hash} is {}: execution requires a live \
                         approval",
                        record.state.name()
                    ),
                ));
            }
            JobState::Failed => {
                // Recovery from the record: the retained
                // rounds stand, the consumed approval
                // stands, and the recovery itself is a
                // recorded revision — never a silent restart.
                record.state = JobState::Executing;
                record.revise(
                    "executing",
                    now,
                    "torogao-comfy",
                    "recovered from failed; retained rounds preserved",
                );
                record.error = None;
            }
            JobState::Approved => {
                let approval = record
                    .approval
                    .clone()
                    .expect("an approved job holds an approval");
                if approval.expires_unix <= now {
                    return Err(refuse(
                        RefusalKind::UnapprovedExecution,
                        format!(
                            "approval for job {target_job_hash} expired at {} \
                             (now {now})",
                            approval.expires_unix
                        ),
                    ));
                }
                record.approval.as_mut().expect("approval").consumed = true;
                record.state = JobState::Executing;
                record.revise(
                    "executing",
                    now,
                    "torogao-comfy",
                    "approval consumed; execution begins",
                );
            }
            JobState::Executing => {}
        }
        let workflow = self
            .registry
            .lookup(&record.workflow_sha256)
            .ok_or_else(|| {
                refuse(
                    RefusalKind::UnregisteredWorkflow,
                    format!(
                        "workflow {} is no longer registered",
                        record.workflow_sha256
                    ),
                )
            })?
            .clone();
        if record.verification_log.is_empty() {
            self.run_fetches(&mut record, &declaration, now)?;
            self.verify_boundary(&mut record, &declaration, &workflow, now)?;
        }
        let retained = record.rounds_retained();
        if retained >= declaration.round_budget {
            return Err(refuse(
                RefusalKind::BudgetExceeded,
                format!(
                    "job {target_job_hash} has retained {retained} round(s) of a \
                     budget of {}: a further round is refused",
                    declaration.round_budget
                ),
            ));
        }
        let class = class_for_workflow(&record.workflow_name);
        let mut backend = (self.backend_factory)(class);
        if !backend.reachable() {
            record.state = JobState::Failed;
            record.error = Some(format!(
                "{}: the {:?} backend is not reachable",
                RefusalKind::BackendUnreachable.name(),
                class.name()
            ));
            record.revise(
                "failed",
                now,
                "torogao-comfy",
                "backend unreachable; job recoverable",
            );
            self.save_record(&record)?;
            return Err(refuse(
                RefusalKind::BackendUnreachable,
                format!("the {:?} backend is not reachable", class.name()),
            ));
        }
        self.ensure_custody(&mut record, class, now);
        let bound = self.bind_graph(&mut record, &workflow, &declaration, retained)?;
        let attempt_no = record.attempts.len() as u32 + 1;
        let prompt_id = match backend.submit(&bound, target_job_hash) {
            Ok(prompt_id) => prompt_id,
            Err(e) => {
                record.attempts.push(AttemptRecord {
                    attempt: attempt_no,
                    round: None,
                    prompt_id: None,
                    submitted_unix: now,
                    finished_unix: Some(now),
                    outcome: format!("submit_failed: {}", e.message),
                });
                if e.unreachable {
                    record.state = JobState::Failed;
                }
                self.save_record(&record)?;
                return Err(refuse(
                    if e.unreachable {
                        RefusalKind::BackendUnreachable
                    } else {
                        RefusalKind::Validation
                    },
                    e.message,
                ));
            }
        };
        let started = Instant::now();
        let entry = loop {
            match backend.history(&prompt_id) {
                Ok(Some(entry)) => break entry,
                Ok(None) => {
                    if started.elapsed() > self.config.poll_deadline {
                        record.attempts.push(AttemptRecord {
                            attempt: attempt_no,
                            round: None,
                            prompt_id: Some(prompt_id.clone()),
                            submitted_unix: now,
                            finished_unix: Some(now),
                            outcome: "poll_deadline: backend never reached a \
                                      terminal state"
                                .to_string(),
                        });
                        record.state = JobState::Failed;
                        self.save_record(&record)?;
                        return Err(refuse(
                            RefusalKind::BackendUnreachable,
                            "poll deadline exceeded waiting for the backend",
                        ));
                    }
                    std::thread::sleep(self.config.poll_interval);
                }
                Err(e) => {
                    record.attempts.push(AttemptRecord {
                        attempt: attempt_no,
                        round: None,
                        prompt_id: Some(prompt_id.clone()),
                        submitted_unix: now,
                        finished_unix: Some(now),
                        outcome: format!("poll_failed: {}", e.message),
                    });
                    if e.unreachable {
                        record.state = JobState::Failed;
                    }
                    self.save_record(&record)?;
                    return Err(refuse(
                        if e.unreachable {
                            RefusalKind::BackendUnreachable
                        } else {
                            RefusalKind::Validation
                        },
                        e.message,
                    ));
                }
            }
        };
        if let crate::backend::BackendStatus::Failed(message) = entry.status {
            record.attempts.push(AttemptRecord {
                attempt: attempt_no,
                round: None,
                prompt_id: Some(prompt_id),
                submitted_unix: now,
                finished_unix: Some(now),
                outcome: format!("backend_failed: {message}"),
            });
            self.save_record(&record)?;
            return Ok(RoundReport::AttemptFailed { message });
        }
        let egress = backend.take_egress_attempts();
        if egress > 0 {
            record.attempts.push(AttemptRecord {
                attempt: attempt_no,
                round: None,
                prompt_id: Some(prompt_id),
                submitted_unix: now,
                finished_unix: Some(now),
                outcome: format!("egress_attempt: {egress} mid-run fetch attempt(s)"),
            });
            record.state = JobState::Refused;
            record.error = Some(format!(
                "{}: the backend observed {egress} mid-run egress attempt(s); \
                 outputs are not frozen",
                RefusalKind::UndeclaredDownload.name()
            ));
            record.revise(
                "refused",
                now,
                "torogao-comfy",
                "undeclared_download: mid-run egress attempt",
            );
            self.save_record(&record)?;
            return Err(refuse(
                RefusalKind::UndeclaredDownload,
                format!(
                    "the backend observed {egress} mid-run egress attempt(s) not \
                     present in the approved fetch list"
                ),
            ));
        }
        if entry.outputs.is_empty() {
            record.attempts.push(AttemptRecord {
                attempt: attempt_no,
                round: None,
                prompt_id: Some(prompt_id),
                submitted_unix: now,
                finished_unix: Some(now),
                outcome: "completed_no_outputs".to_string(),
            });
            self.save_record(&record)?;
            return Ok(RoundReport::AttemptFailed {
                message: "the backend completed with no outputs".to_string(),
            });
        }
        let round = retained + 1;
        let job_dir = self.job_dir(&record.lane, target_job_hash);
        let mut frozen = Vec::new();
        for file in &entry.outputs {
            let rel = format!("outputs/round-{round}/{}", file.filename);
            let dest = job_dir.join(&rel);
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    refuse(RefusalKind::Validation, format!("cannot stage output: {e}"))
                })?;
            }
            let (bytes, sha) = backend.fetch_output(file, &dest).map_err(|e| {
                refuse(
                    if e.unreachable {
                        RefusalKind::BackendUnreachable
                    } else {
                        RefusalKind::Validation
                    },
                    format!("freezing {} failed: {}", file.filename, e.message),
                )
            })?;
            let (width, height) = png_dimensions_of_file(&dest);
            frozen.push(OutputRecord {
                path: rel,
                filename: file.filename.clone(),
                kind: file.kind.clone(),
                sha256: sha,
                bytes,
                width,
                height,
                round,
                review: None,
                finalised: false,
            });
        }
        record.outputs.extend(frozen.iter().cloned());
        record.attempts.push(AttemptRecord {
            attempt: attempt_no,
            round: Some(round),
            prompt_id: Some(prompt_id),
            submitted_unix: now,
            finished_unix: Some(now),
            outcome: format!("retained: {} output(s)", frozen.len()),
        });
        record.revise(
            "executing",
            now,
            "torogao-comfy",
            format!("round {round} retained ({} output(s))", frozen.len()),
        );
        self.save_record(&record)?;
        Ok(RoundReport::Retained {
            round,
            outputs: frozen,
        })
    }

    /// Run the declared fetches (between approval and
    /// execution, C1 §4.2): each fetched artefact's bytes
    /// are hashed; a mismatch is quarantined — never
    /// installed into the usable location — and refuses
    /// the job with `fetch_integrity_failure`.
    fn run_fetches(
        &mut self,
        record: &mut JobRecord,
        declaration: &Declaration,
        now: u64,
    ) -> Result<(), Refusal> {
        for fetch in &declaration.fetches {
            let installed = self.config.fetch_install_dir.join(&fetch.dest_name);
            if let Ok((hash, _)) = sha256_file(&installed) {
                if hash == fetch.sha256 {
                    record.fetch_log.push(FetchLogEntry {
                        source: fetch.source.clone(),
                        sha256: fetch.sha256.clone(),
                        actual_sha256: hash,
                        bytes: 0,
                        dest_name: fetch.dest_name.clone(),
                        quarantined: false,
                    });
                    continue;
                }
            }
            let staging = self
                .job_dir(&record.lane, &record.job_hash)
                .join("fetch-staging")
                .join(&fetch.dest_name);
            let bytes = self
                .fetcher
                .fetch(&fetch.source, &staging, fetch.bytes_max)
                .map_err(|e| {
                    refuse(
                        RefusalKind::Validation,
                        format!("fetch of {:?} failed: {e}", fetch.source),
                    )
                })?;
            let (actual, _) = sha256_file(&staging)
                .map_err(|e| refuse(RefusalKind::Validation, format!("hashing fetch: {e}")))?;
            if actual != fetch.sha256 {
                let quarantine = self
                    .config
                    .records_root
                    .join("quarantine")
                    .join(format!("{}-{}", record.job_hash, fetch.dest_name));
                if let Some(parent) = quarantine.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::rename(&staging, &quarantine);
                record.fetch_log.push(FetchLogEntry {
                    source: fetch.source.clone(),
                    sha256: fetch.sha256.clone(),
                    actual_sha256: actual.clone(),
                    bytes,
                    dest_name: fetch.dest_name.clone(),
                    quarantined: true,
                });
                record.state = JobState::Refused;
                record.error = Some(format!(
                    "{}: fetched {} hashes to {actual}, declared {}",
                    RefusalKind::FetchIntegrityFailure.name(),
                    fetch.dest_name,
                    fetch.sha256
                ));
                record.revise(
                    "refused",
                    now,
                    "torogao-comfy",
                    "fetch_integrity_failure: fetched bytes quarantined",
                );
                self.save_record(record)?;
                return Err(refuse(
                    RefusalKind::FetchIntegrityFailure,
                    format!(
                        "fetched {} hashes to {actual}, expected {}; the bytes \
                         are quarantined and were never installed",
                        fetch.dest_name, fetch.sha256
                    ),
                ));
            }
            std::fs::create_dir_all(&self.config.fetch_install_dir)
                .map_err(|e| refuse(RefusalKind::Validation, format!("install dir: {e}")))?;
            std::fs::rename(&staging, &installed)
                .map_err(|e| refuse(RefusalKind::Validation, format!("install fetch: {e}")))?;
            record.fetch_log.push(FetchLogEntry {
                source: fetch.source.clone(),
                sha256: fetch.sha256.clone(),
                actual_sha256: actual,
                bytes,
                dest_name: fetch.dest_name.clone(),
                quarantined: false,
            });
        }
        Ok(())
    }

    /// The verification point (C1 §5.2): immediately
    /// before submission, re-verify every declared
    /// artefact hash against disk bytes, the workflow
    /// bytes against the approved hash, the pack manifests
    /// against their submit baselines, and every bound
    /// artefact parameter (canvas) against its hash.
    fn verify_boundary(
        &mut self,
        record: &mut JobRecord,
        declaration: &Declaration,
        workflow: &RegisteredWorkflow,
        now: u64,
    ) -> Result<(), Refusal> {
        for model in &declaration.models {
            let Some(path) = self.artefact_file(&model.sha256, workflow) else {
                return Err(self.boundary_refusal(
                    record,
                    now,
                    format!(
                        "artefact {} vanished between submission and execution",
                        model.sha256
                    ),
                ));
            };
            let (actual, _) = sha256_file(&path)
                .map_err(|e| refuse(RefusalKind::Validation, format!("hashing artefact: {e}")))?;
            let ok = actual == model.sha256;
            record.verification_log.push(VerificationEntry {
                artefact: model.role.clone(),
                expected: model.sha256.clone(),
                actual: actual.clone(),
                ok,
            });
            if !ok {
                record.state = JobState::Refused;
                record.error = Some(format!(
                    "{}: artefact {} expected {}, actual {actual}",
                    RefusalKind::HashMismatch.name(),
                    model.role,
                    model.sha256
                ));
                record.revise(
                    "refused",
                    now,
                    "torogao-comfy",
                    "hash_mismatch at the verification point",
                );
                self.save_record(record)?;
                return Err(refuse(
                    RefusalKind::HashMismatch,
                    format!(
                        "artefact {} ({}): expected {}, actual {actual} — the \
                         substitute is never loaded",
                        model.role,
                        path.display(),
                        model.sha256
                    ),
                ));
            }
        }
        let disk_hash = self
            .registry
            .rehash_graph_file(workflow)
            .map_err(|e| refuse(RefusalKind::Validation, format!("re-reading workflow: {e}")))?;
        let drift_ok = disk_hash == record.workflow_sha256;
        record.verification_log.push(VerificationEntry {
            artefact: "workflow".to_string(),
            expected: record.workflow_sha256.clone(),
            actual: disk_hash.clone(),
            ok: drift_ok,
        });
        if !drift_ok {
            record.state = JobState::Refused;
            record.error = Some(format!(
                "{}: registered copy now hashes to {disk_hash}, approved {}",
                RefusalKind::WorkflowDrift.name(),
                record.workflow_sha256
            ));
            record.revise(
                "refused",
                now,
                "torogao-comfy",
                "workflow_drift: the registered copy changed after approval",
            );
            self.save_record(record)?;
            return Err(refuse(
                RefusalKind::WorkflowDrift,
                format!(
                    "workflow bytes on disk hash to {disk_hash}, not the approved \
                     {} — the registered copy is what runs, and it changed",
                    record.workflow_sha256
                ),
            ));
        }
        for baseline in record.pack_baselines.clone() {
            let Some((_, root)) = self
                .config
                .pack_roots
                .iter()
                .find(|(name, _)| *name == baseline.name)
            else {
                continue;
            };
            let live = pack_manifest_sha256(root)
                .map_err(|e| refuse(RefusalKind::Validation, format!("pack manifest: {e}")))?;
            let ok = live == baseline.manifest_sha256;
            record.verification_log.push(VerificationEntry {
                artefact: format!("pack:{}", baseline.name),
                expected: baseline.manifest_sha256.clone(),
                actual: live.clone(),
                ok,
            });
            if !ok {
                record.state = JobState::Refused;
                record.error = Some(format!(
                    "{}: node pack {} changed under the pinned job",
                    RefusalKind::HashMismatch.name(),
                    baseline.name
                ));
                record.revise(
                    "refused",
                    now,
                    "torogao-comfy",
                    "hash_mismatch: node pack manifest changed",
                );
                self.save_record(record)?;
                return Err(refuse(
                    RefusalKind::HashMismatch,
                    format!(
                        "node pack {}: manifest at submit was {}, now {live} — \
                         a changed pack is a changed job and never silently runs",
                        baseline.name, baseline.manifest_sha256
                    ),
                ));
            }
        }
        for param in &workflow.parameters {
            if !param.is_artefact() {
                continue;
            }
            let Some(value) = declaration.parameters.get(&param.name) else {
                continue;
            };
            let expected = value
                .get("sha256")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let path = value
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let (actual, _) = sha256_file(Path::new(path)).map_err(|e| {
                refuse(
                    RefusalKind::Validation,
                    format!("hashing parameter {:?}: {e}", param.name),
                )
            })?;
            let ok = actual == expected;
            record.verification_log.push(VerificationEntry {
                artefact: format!("parameter:{}", param.name),
                expected: expected.clone(),
                actual: actual.clone(),
                ok,
            });
            if !ok {
                record.state = JobState::Refused;
                record.error = Some(format!(
                    "{}: parameter {} artefact expected {expected}, actual {actual}",
                    RefusalKind::HashMismatch.name(),
                    param.name
                ));
                record.revise(
                    "refused",
                    now,
                    "torogao-comfy",
                    "hash_mismatch: bound artefact changed",
                );
                self.save_record(record)?;
                return Err(refuse(
                    RefusalKind::HashMismatch,
                    format!(
                        "parameter {:?} binds artefact {expected} but the file \
                         at {path} hashes to {actual}",
                        param.name
                    ),
                ));
            }
        }
        Ok(())
    }

    fn boundary_refusal(&mut self, record: &mut JobRecord, now: u64, detail: String) -> Refusal {
        record.state = JobState::Refused;
        record.error = Some(format!("{}: {detail}", RefusalKind::HashMismatch.name()));
        record.revise(
            "refused",
            now,
            "torogao-comfy",
            "hash_mismatch: artefact vanished",
        );
        let _ = self.save_record(record);
        refuse(RefusalKind::HashMismatch, detail)
    }

    /// Ensure the class instance: launch under custody
    /// when managed and not already live, and record the
    /// custody the job runs under (first execution only).
    fn ensure_custody(&mut self, record: &mut JobRecord, class: RouteClass, now: u64) {
        match &self.custody_mode {
            CustodyMode::External { endpoint } => {
                if record.custody.is_none() {
                    record.custody = Some(json!({
                        "mode": "external",
                        "endpoint": endpoint,
                        "class": class.name(),
                    }));
                }
            }
            CustodyMode::Managed => {
                let live = self
                    .instances
                    .get(&class)
                    .is_some_and(|(handle, _)| self.launcher.is_alive(handle));
                if !live {
                    let plan = custody_plan(
                        class,
                        &self.config.comfy_home,
                        &self.config.runtime_root,
                        &self.config.model_paths_config,
                    );
                    if let Ok(handle) = self.launcher.launch(&plan, now) {
                        if record.custody.is_none() {
                            record.custody = Some(json!({
                                "mode": "managed",
                                "class": class.name(),
                                "port": plan.port,
                                "pid": handle.pid,
                                "argv": plan.argv,
                            }));
                        }
                        self.instances.insert(class, (handle, now));
                    }
                }
                if let Some((_, last_used)) = self.instances.get_mut(&class) {
                    *last_used = now;
                }
            }
        }
    }

    /// Bind a declaration's parameters into a clone of the
    /// registered graph: the registered copy is never
    /// mutated; the bound clone is what submits (C1 §6.2).
    /// Artefact parameters are staged into the instance's
    /// input dir and bound by staged file name; the round's
    /// seed overrides a `seed` parameter (C1 §3).
    fn bind_graph(
        &mut self,
        record: &mut JobRecord,
        workflow: &RegisteredWorkflow,
        declaration: &Declaration,
        retained: u32,
    ) -> Result<Value, Refusal> {
        let mut graph = workflow.graph.clone();
        for param in &workflow.parameters {
            let Some(value) = declaration.parameters.get(&param.name) else {
                continue;
            };
            let bound = if param.is_artefact() {
                let source = value
                    .get("path")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let staged = self.stage_input(record, &param.name, Path::new(source))?;
                Value::String(staged)
            } else if param.name == "seed" {
                let idx = (retained as usize).min(declaration.seeds.len() - 1);
                Value::from(declaration.seeds[idx])
            } else {
                value.clone()
            };
            let node = graph
                .get_mut(&param.node)
                .and_then(Value::as_object_mut)
                .ok_or_else(|| {
                    refuse(
                        RefusalKind::Validation,
                        format!(
                            "registered graph has no node {} for parameter {:?}",
                            param.node, param.name
                        ),
                    )
                })?;
            let inputs = node
                .get_mut("inputs")
                .and_then(Value::as_object_mut)
                .ok_or_else(|| {
                    refuse(
                        RefusalKind::Validation,
                        format!("node {} has no inputs object", param.node),
                    )
                })?;
            inputs.insert(param.input.clone(), bound);
        }
        Ok(graph)
    }

    /// Stage an input artefact into the instance's input
    /// directory under a job-scoped name; returns the file
    /// name the graph binds.
    fn stage_input(
        &self,
        record: &JobRecord,
        param_name: &str,
        source: &Path,
    ) -> Result<String, Refusal> {
        let class = class_for_workflow(&record.workflow_name);
        let input_dir = match &self.custody_mode {
            CustodyMode::Managed => {
                custody_plan(
                    class,
                    &self.config.comfy_home,
                    &self.config.runtime_root,
                    &self.config.model_paths_config,
                )
                .input_dir
            }
            CustodyMode::External { .. } => {
                self.job_dir(&record.lane, &record.job_hash).join("input")
            }
        };
        std::fs::create_dir_all(&input_dir)
            .map_err(|e| refuse(RefusalKind::Validation, format!("input dir: {e}")))?;
        let basename = source
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("input.bin");
        let staged_name = format!("{}-{param_name}-{basename}", record.job_hash);
        std::fs::copy(source, input_dir.join(&staged_name)).map_err(|e| {
            refuse(
                RefusalKind::Validation,
                format!("staging input {}: {e}", source.display()),
            )
        })?;
        Ok(staged_name)
    }

    /// Close a job whose rounds are retained:
    /// executing → recorded (terminal success).
    pub fn close(&mut self, target_job_hash: &str, now: u64) -> Result<(), Refusal> {
        let mut record = self.load_record(target_job_hash)?;
        match record.state {
            JobState::Recorded => Ok(()),
            JobState::Executing if record.rounds_retained() >= 1 => {
                record.state = JobState::Recorded;
                record.revise(
                    "recorded",
                    now,
                    "torogao-comfy",
                    "outputs frozen and record complete",
                );
                self.save_record(&record)
            }
            other => Err(refuse(
                RefusalKind::Validation,
                format!(
                    "job {target_job_hash} is {} with {} round(s) retained: it \
                     cannot close",
                    other.name(),
                    record.rounds_retained()
                ),
            )),
        }
    }

    /// Record a review against an output. A review can
    /// mark an output at most `candidate` — review never
    /// accepts (C1 §7).
    pub fn review(
        &mut self,
        target_job_hash: &str,
        output_sha256: &str,
        mark: &str,
        reviewer: &str,
        now: u64,
    ) -> Result<(), Refusal> {
        let mut record = self.load_record(target_job_hash)?;
        if record.state != JobState::Recorded {
            return Err(refuse(
                RefusalKind::Validation,
                format!(
                    "job {target_job_hash} is {}: reviews attach to recorded jobs",
                    record.state.name()
                ),
            ));
        }
        if mark != "candidate" {
            return Err(refuse(
                RefusalKind::Validation,
                format!(
                    "a review can mark an output at most \"candidate\" (C1 \
                     section 7); {mark:?} is an acceptance, which is the \
                     approver's separate act"
                ),
            ));
        }
        let Some(output) = record
            .outputs
            .iter_mut()
            .find(|o| o.sha256 == output_sha256)
        else {
            return Err(refuse(
                RefusalKind::Validation,
                format!("job {target_job_hash} holds no output {output_sha256}"),
            ));
        };
        output.review = Some("candidate".to_string());
        record.revise(
            "recorded",
            now,
            reviewer,
            format!("review: output {output_sha256} marked candidate"),
        );
        self.save_record(&record)
    }

    /// Finalise one nominated output: the confirmation
    /// must be exactly `finalize:<job_hash>:<round>:
    /// <output_sha256>`; the output's hash is re-verified
    /// under the run lock before publishing, and only the
    /// nominated output is published (C1 §7).
    pub fn finalise(
        &mut self,
        target_job_hash: &str,
        confirmation: &str,
        approver: &str,
        now: u64,
    ) -> Result<PathBuf, Refusal> {
        let mut record = self.load_record(target_job_hash)?;
        if record.state != JobState::Recorded {
            return Err(refuse(
                RefusalKind::Validation,
                format!(
                    "job {target_job_hash} is {}: finalisation acts on recorded \
                     jobs",
                    record.state.name()
                ),
            ));
        }
        let parts: Vec<&str> = confirmation.split(':').collect();
        if parts.len() != 4 || parts[0] != "finalize" || parts[1] != target_job_hash {
            return Err(refuse(
                RefusalKind::FinaliseMismatch,
                format!(
                    "confirmation {confirmation:?} does not bind to job \
                     {target_job_hash}: expected \
                     finalize:{target_job_hash}:<round>:<output_sha256>"
                ),
            ));
        }
        let round: u32 = parts[2].parse().map_err(|_| {
            refuse(
                RefusalKind::FinaliseMismatch,
                format!("confirmation round {:?} is not a round number", parts[2]),
            )
        })?;
        let output_sha = parts[3];
        let declaration = parse_declaration(&record.declaration)?;
        let Some(output) = record
            .outputs
            .iter()
            .find(|o| o.round == round && o.sha256 == output_sha)
            .cloned()
        else {
            return Err(refuse(
                RefusalKind::FinaliseMismatch,
                format!(
                    "job {target_job_hash} holds no output {output_sha} from \
                     round {round}: only the nominated output can be finalised"
                ),
            ));
        };
        if output.review.as_deref() != Some("candidate") {
            return Err(refuse(
                RefusalKind::FinaliseMismatch,
                format!(
                    "output {output_sha} (round {round}) is not a reviewed \
                     candidate: finalisation publishes a reviewed candidate, \
                     never an unreviewed round (C1 section 7)"
                ),
            ));
        }
        let frozen = self
            .job_dir(&record.lane, target_job_hash)
            .join(&output.path);
        let (actual, _) = sha256_file(&frozen)
            .map_err(|e| refuse(RefusalKind::Validation, format!("re-hashing output: {e}")))?;
        if actual != output_sha {
            return Err(refuse(
                RefusalKind::HashMismatch,
                format!(
                    "output {output_sha} re-hashes to {actual} under the run \
                     lock: finalisation refuses"
                ),
            ));
        }
        let mut publish_dir = self.config.records_root.join(&record.lane);
        if let Some(subdir) = &declaration.output_subdir {
            publish_dir = publish_dir.join(subdir);
        } else {
            publish_dir = publish_dir.join("published");
        }
        let publish_dir = publish_dir.join(target_job_hash);
        std::fs::create_dir_all(&publish_dir)
            .map_err(|e| refuse(RefusalKind::Validation, format!("publish dir: {e}")))?;
        let published = publish_dir.join(&output.filename);
        std::fs::copy(&frozen, &published)
            .map_err(|e| refuse(RefusalKind::Validation, format!("publishing output: {e}")))?;
        if let Some(stored) = record
            .outputs
            .iter_mut()
            .find(|o| o.sha256 == output_sha && o.round == round)
        {
            stored.finalised = true;
        }
        record.finalisation = Some(FinalisationRecord {
            round,
            output_sha256: output_sha.to_string(),
            approver: approver.to_string(),
            unix: now,
            published_path: published.to_string_lossy().to_string(),
        });
        record.revise(
            "recorded",
            now,
            approver,
            format!("finalised round {round} output {output_sha}"),
        );
        self.save_record(&record)?;
        Ok(published)
    }

    /// Read a job's recovery report from its record.
    pub fn recover(&self, target_job_hash: &str) -> Result<RecoveryReport, Refusal> {
        let record = self.load_record(target_job_hash)?;
        let next_actions = match record.state {
            JobState::Submitted => vec!["approve".to_string()],
            JobState::Approved => vec!["execute_round".to_string()],
            JobState::Executing | JobState::Failed => vec![
                "execute_round: resumes from the record; retained rounds are \
                 not re-executed and no second approval is needed"
                    .to_string(),
            ],
            JobState::Recorded => vec!["review".to_string(), "finalise".to_string()],
            JobState::Refused => Vec::new(),
        };
        Ok(RecoveryReport {
            state: record.state,
            rounds_retained: record.rounds_retained(),
            attempts: record.attempts.len() as u32,
            approval_consumed: record.approval.as_ref().is_some_and(|a| a.consumed),
            next_actions,
        })
    }

    /// Read a job's record, if one exists.
    pub fn record(&self, target_job_hash: &str) -> Option<JobRecord> {
        self.find_record(target_job_hash)
    }

    /// Stop custody instances idle beyond the configured
    /// timeout (DESIGN §2.3: stopped on idle timeout or
    /// explicit stop).
    pub fn stop_idle(&mut self, now: u64) {
        let idle: Vec<RouteClass> = self
            .instances
            .iter()
            .filter(|(_, (_, last_used))| {
                now.saturating_sub(*last_used) > self.config.idle_stop_secs
            })
            .map(|(class, _)| *class)
            .collect();
        for class in idle {
            if let Some((handle, _)) = self.instances.remove(&class) {
                let _ = self.launcher.stop(&handle);
            }
        }
    }

    // ------------------------------------------------------------------
    // Record storage.

    fn job_dir(&self, lane: &str, target_job_hash: &str) -> PathBuf {
        self.config.records_root.join(lane).join(target_job_hash)
    }

    fn find_record(&self, target_job_hash: &str) -> Option<JobRecord> {
        for lane in [Lane::Nsfw.name(), Lane::Sfw.name()] {
            let path = self.job_dir(lane, target_job_hash).join("record.json");
            if let Ok(text) = std::fs::read_to_string(&path) {
                if let Ok(record) = serde_json::from_str(&text) {
                    return Some(record);
                }
            }
        }
        None
    }

    fn load_record(&self, target_job_hash: &str) -> Result<JobRecord, Refusal> {
        self.find_record(target_job_hash).ok_or_else(|| {
            refuse(
                RefusalKind::Validation,
                format!("no job record for {target_job_hash}"),
            )
        })
    }

    fn save_record(&self, record: &JobRecord) -> Result<(), Refusal> {
        save_json(
            &self
                .job_dir(&record.lane, &record.job_hash)
                .join("record.json"),
            record,
        )
        .map_err(|e| refuse(RefusalKind::Validation, format!("writing job record: {e}")))
    }

    fn idempotency_index(&self) -> BTreeMap<String, String> {
        load_json(&self.config.records_root.join("idempotency.json")).unwrap_or_default()
    }

    fn save_idempotency_index(&self, index: &BTreeMap<String, String>) {
        let _ = save_json(&self.config.records_root.join("idempotency.json"), index);
    }

    /// Locate the file a declared artefact hash resolves
    /// to: the registry-declared path, or the fetch
    /// install dir under the declared file / fetch name.
    fn artefact_file(&self, sha256: &str, workflow: &RegisteredWorkflow) -> Option<PathBuf> {
        if let Some(artefact) = workflow.artefacts.iter().find(|a| a.sha256 == sha256) {
            if !artefact.path.is_empty() {
                let path = expand_home(&artefact.path, &self.config.home_dir);
                if path.exists() {
                    return Some(path);
                }
            }
            let installed = self.config.fetch_install_dir.join(&artefact.file);
            if installed.exists() {
                return Some(installed);
            }
        }
        None
    }

    fn log_integrity(&self, event: &str) {
        let path = self.config.records_root.join("integrity.jsonl");
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let _ = writeln!(file, "{}", json!({"event": event}));
        }
    }
}

/// Expand a leading `~/` against `home`; absolute and
/// other relative paths pass through.
fn expand_home(path: &str, home: &Path) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        home.join(rest)
    } else if path == "~" {
        home.to_path_buf()
    } else {
        PathBuf::from(path)
    }
}

/// The PNG dimensions of a file's first bytes, when it is
/// a PNG — reads only the IHDR, never the whole file.
fn png_dimensions_of_file(path: &Path) -> (Option<u32>, Option<u32>) {
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(path) else {
        return (None, None);
    };
    let mut head = [0u8; 24];
    if file.read_exact(&mut head).is_err() {
        return (None, None);
    }
    match png_dimensions(&head) {
        Some((w, h)) => (Some(w), Some(h)),
        None => (None, None),
    }
}

/// Load a JSON file, when it exists and parses.
fn load_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Write a JSON value atomically: temp file in the same
/// directory, then rename — a killed driver never leaves
/// a half-written record.
fn save_json<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut text = serde_json::to_string_pretty(value).expect("record values always serialise");
    text.push('\n');
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, text)?;
    std::fs::rename(&temp, path)
}
