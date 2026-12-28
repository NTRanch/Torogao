//! The C1 conformance harness (CONTRACT.md §11, items
//! 1–17), executed against the stub backend — the M2
//! gate. Every test names the checklist item it proves.
//! The adversarial cases (items 4, 5, 6) run in the same
//! session as the happy paths they attack.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use torogao_comfy::backend::{StubBackend, StubRound};
use torogao_comfy::custody::{CustodyMode, FakeLauncher};
use torogao_comfy::driver::{
    Approval, Driver, DriverConfig, FakeFetcher, JobState, LocalFetcher, StandingApproval,
};
use torogao_comfy::registry::Registry;
use torogao_comfy::{RefusalKind, canonical_bytes, discover, sha256_hex};

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("torogao-comfy-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&path).expect("temp dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A header-honest PNG fixture (signature + IHDR + tag),
/// the brokers' fixture discipline.
fn png(tag: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    bytes.extend_from_slice(&13u32.to_be_bytes());
    bytes.extend_from_slice(b"IHDR");
    bytes.extend_from_slice(&64u32.to_be_bytes());
    bytes.extend_from_slice(&48u32.to_be_bytes());
    bytes.extend_from_slice(tag);
    bytes
}

/// A built fixture: a one-workflow registry, a tiny model
/// artefact on disk, a canvas on disk.
struct Fixture {
    root: TempDir,
    registry: PathBuf,
    records: PathBuf,
    graph_hash: String,
    artefact_path: PathBuf,
    artefact_sha: String,
    canvas_path: PathBuf,
    canvas_sha: String,
}

fn fixture(tag: &str, with_artefact: bool) -> Fixture {
    let root = TempDir::new(tag);
    let registry = root.path().join("registry");
    let wf_dir = registry.join("stub-edit");
    std::fs::create_dir_all(&wf_dir).expect("wf dir");
    std::fs::create_dir_all(registry.join("tools")).expect("tools dir");
    let real_allowlist =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../workflows/comfy/tools/allowlist.toml");
    std::fs::copy(&real_allowlist, registry.join("tools/allowlist.toml")).expect("allowlist copy");

    let graph = json!({
        "1": {"class_type": "LoadImage", "inputs": {"image": "placeholder.png"}},
        "2": {"class_type": "SaveImage", "inputs": {
            "images": ["1", 0], "filename_prefix": "stub"}},
    });
    let graph_bytes = canonical_bytes(&graph);
    let graph_hash = sha256_hex(&graph_bytes);
    std::fs::write(wf_dir.join("graph.json"), &graph_bytes).expect("graph");

    let artefact_bytes = b"stub-model-bytes".to_vec();
    let artefact_sha = sha256_hex(&artefact_bytes);
    let artefact_path = root.path().join("stub-model.safetensors");
    if with_artefact {
        std::fs::write(&artefact_path, &artefact_bytes).expect("artefact");
    }
    let canvas_bytes = png(b"canvas");
    let canvas_sha = sha256_hex(&canvas_bytes);
    let canvas_path = root.path().join("canvas.png");
    std::fs::write(&canvas_path, &canvas_bytes).expect("canvas");

    std::fs::write(
        wf_dir.join("workflow.toml"),
        format!(
            "name = \"stub-edit\"\nversion = \"1\"\nlane = \"nsfw\"\n\
             class = \"production\"\ngraph = \"graph.json\"\n\
             graph_sha256 = \"{graph_hash}\"\nrequires_canvas = true\n\n\
             [[parameters]]\nname = \"canvas\"\nnode = \"1\"\ninput = \"image\"\n\
             kind = \"canvas\"\nrequired = true\n\n\
             [[parameters]]\nname = \"seed\"\nnode = \"2\"\ninput = \"seed\"\n\
             kind = \"int\"\nrequired = false\n\n\
             [[parameters]]\nname = \"filename_prefix\"\nnode = \"2\"\n\
             input = \"filename_prefix\"\nkind = \"string\"\nrequired = true\n\n\
             [[artefacts]]\nrole = \"checkpoint\"\nfile = \"stub-model.safetensors\"\n\
             sha256 = \"{artefact_sha}\"\nbytes = {}\npath = {:?}\n",
            artefact_bytes.len(),
            artefact_path.to_string_lossy(),
        ),
    )
    .expect("workflow.toml");
    std::fs::write(wf_dir.join("nodes.toml"), "core_only = true\n").expect("nodes.toml");
    std::fs::write(
        registry.join("REGISTRY.toml"),
        format!(
            "[registry]\nversion = \"1\"\n\n[[workflow]]\nname = \"stub-edit\"\n\
             version = \"1\"\nclass = \"production\"\ndir = \"stub-edit\"\n\
             graph = \"graph.json\"\ngraph_sha256 = \"{graph_hash}\"\n"
        ),
    )
    .expect("REGISTRY.toml");
    Fixture {
        records: root.path().join("records"),
        root,
        registry,
        graph_hash,
        artefact_path,
        artefact_sha,
        canvas_path,
        canvas_sha,
    }
}

fn driver(fx: &Fixture, stub: StubBackend) -> Driver {
    let registry = Registry::load(&fx.registry).expect("fixture registry loads");
    let mut config = DriverConfig::new(fx.records.clone(), fx.root.path().to_path_buf());
    config.poll_interval = Duration::ZERO;
    config.poll_deadline = Duration::from_secs(5);
    let stub_factory = stub.clone();
    Driver::new(
        registry,
        config,
        Box::new(move |_class| Box::new(stub_factory.clone())),
        Box::new(FakeLauncher::new()),
        Box::new(FakeFetcher::default()),
        CustodyMode::External {
            endpoint: "http://127.0.0.1:0/stub".to_string(),
        },
    )
}

fn standing(fx: &Fixture) -> StandingApproval {
    StandingApproval {
        approver: "owner".to_string(),
        requester: "test-lane".to_string(),
        workflow_hashes: vec![fx.graph_hash.clone()],
        expires_unix: 4_102_444_800,
    }
}

fn declaration(fx: &Fixture, key: &str) -> Value {
    json!({
        "workflow": fx.graph_hash,
        "parameters": {
            "canvas": {"sha256": fx.canvas_sha, "path": fx.canvas_path.to_string_lossy()},
            "filename_prefix": "stub",
            "seed": 7,
        },
        "models": [{"role": "checkpoint", "sha256": fx.artefact_sha, "source": "fixture"}],
        "seeds": [7, 8],
        "round_budget": 2,
        "idempotency_key": key,
        "lane": "nsfw",
        "requester": "test-lane",
    })
}

fn approved_driver(fx: &Fixture, stub: StubBackend) -> Driver {
    let mut driver = driver(fx, stub);
    driver.add_standing_approval(standing(fx));
    driver
}

const NOW: u64 = 1_700_000_000;

/// Item 1: a valid declaration enters `submitted` with a
/// stable job hash; the same key + declaration returns
/// the same job.
#[test]
fn item01_submit_freezes_a_stable_job_hash() {
    let fx = fixture("i01", true);
    let mut driver = driver(&fx, StubBackend::new(vec![]));
    let body = declaration(&fx, "k1");
    let hash = driver.submit(&body, NOW).expect("submit");
    assert_eq!(hash.len(), 64);
    let record = driver.record(&hash).expect("record");
    assert_eq!(record.state, JobState::Submitted);
    let again = driver.submit(&body, NOW).expect("resubmit");
    assert_eq!(again, hash);
}

/// Item 2: executing an unapproved job is refused
/// `unapproved_execution`; nothing reaches the backend.
#[test]
fn item02_unapproved_execution_is_refused() {
    let fx = fixture("i02", true);
    let stub = StubBackend::new(vec![StubRound::Succeed(vec![(
        "o.png".to_string(),
        png(b"x"),
    )])]);
    let mut driver = driver(&fx, stub.clone());
    let hash = driver.submit(&declaration(&fx, "k2"), NOW).expect("submit");
    let refusal = driver.execute_round(&hash, NOW).expect_err("must refuse");
    assert_eq!(refusal.kind, RefusalKind::UnapprovedExecution);
    assert!(stub.submissions().is_empty(), "nothing reached the backend");
}

/// Item 3: approve → execute → outputs recorded with
/// hashes; the record cites declaration, approval,
/// verifications, outputs.
#[test]
fn item03_the_happy_path_records_everything() {
    let fx = fixture("i03", true);
    let out_bytes = png(b"result");
    let stub = StubBackend::new(vec![StubRound::Succeed(vec![(
        "o.png".to_string(),
        out_bytes.clone(),
    )])]);
    let mut driver = approved_driver(&fx, stub);
    let hash = driver.submit(&declaration(&fx, "k3"), NOW).expect("submit");
    let record = driver.record(&hash).expect("record");
    assert_eq!(record.state, JobState::Approved);
    let report = driver.execute_round(&hash, NOW).expect("execute");
    let torogao_comfy::driver::RoundReport::Retained { round, outputs } = report else {
        panic!("round must retain");
    };
    assert_eq!(round, 1);
    assert_eq!(outputs[0].sha256, sha256_hex(&out_bytes));
    driver.close(&hash, NOW).expect("close");
    let record = driver.record(&hash).expect("record");
    assert_eq!(record.state, JobState::Recorded);
    assert!(!record.verification_log.is_empty());
    assert!(record.approval.is_some_and(|a| a.consumed));
    // The record on disk is complete JSON citing the
    // declaration verbatim.
    let text = std::fs::read_to_string(fx.records.join("nsfw").join(&hash).join("record.json"))
        .expect("record file");
    let parsed: Value = serde_json::from_str(&text).expect("record json");
    assert_eq!(parsed["job_hash"], hash);
    assert_eq!(parsed["declaration"]["idempotency_key"], "k3");
}

/// Item 4 (registration half): a workflow containing a
/// downloader node refuses at registration with
/// `node_banned`; a registry poisoned after the driver
/// was built refuses at submit with
/// `node_not_allowlisted`.
#[test]
fn item04a_banned_nodes_refuse_registration_and_submit() {
    let fx = fixture("i04a", true);
    // Poison the graph: add a downloader node, refresh
    // the hashes so ONLY the lint violation trips.
    let graph_path = fx.registry.join("stub-edit/graph.json");
    let mut graph: Value =
        serde_json::from_slice(&std::fs::read(&graph_path).expect("graph")).expect("json");
    graph["9"] = json!({"class_type": "DownloadCheckpoint", "inputs": {}});
    let bytes = canonical_bytes(&graph);
    let new_hash = sha256_hex(&bytes);
    std::fs::write(&graph_path, &bytes).expect("poison graph");
    for rel in ["REGISTRY.toml", "stub-edit/workflow.toml"] {
        let path = fx.registry.join(rel);
        let text = std::fs::read_to_string(&path).expect("toml");
        std::fs::write(&path, text.replace(&fx.graph_hash, &new_hash)).expect("refresh");
    }
    let err = Registry::load(&fx.registry).expect_err("lint must refuse");
    assert!(
        err.violations.iter().any(|v| v.starts_with("node_banned")),
        "violations: {:?}",
        err.violations
    );
    // And through the driver: built clean, poisoned after.
    let fx2 = fixture("i04a2", true);
    let mut driver = driver(&fx2, StubBackend::new(vec![]));
    let graph_path = fx2.registry.join("stub-edit/graph.json");
    let mut graph: Value =
        serde_json::from_slice(&std::fs::read(&graph_path).expect("graph")).expect("json");
    graph["9"] = json!({"class_type": "DownloadCheckpoint", "inputs": {}});
    let bytes = canonical_bytes(&graph);
    let new_hash = sha256_hex(&bytes);
    std::fs::write(&graph_path, &bytes).expect("poison graph");
    for rel in ["REGISTRY.toml", "stub-edit/workflow.toml"] {
        let path = fx2.registry.join(rel);
        let text = std::fs::read_to_string(&path).expect("toml");
        std::fs::write(&path, text.replace(&fx2.graph_hash, &new_hash)).expect("refresh");
    }
    let mut body = declaration(&fx2, "k4");
    body["workflow"] = json!(new_hash);
    let refusal = driver.submit(&body, NOW).expect_err("submit must refuse");
    assert_eq!(refusal.kind, RefusalKind::NodeNotAllowlisted);
}

/// Item 4 (execution half): a backend that observes a
/// mid-run egress attempt stops the job with
/// `undeclared_download`; no output is frozen.
#[test]
fn item04b_mid_run_egress_refuses_undeclared_download() {
    let fx = fixture("i04b", true);
    let stub = StubBackend::new(vec![StubRound::Egress(vec![(
        "o.png".to_string(),
        png(b"x"),
    )])]);
    let mut driver = approved_driver(&fx, stub);
    let hash = driver
        .submit(&declaration(&fx, "k4b"), NOW)
        .expect("submit");
    let refusal = driver.execute_round(&hash, NOW).expect_err("must refuse");
    assert_eq!(refusal.kind, RefusalKind::UndeclaredDownload);
    let record = driver.record(&hash).expect("record");
    assert_eq!(record.state, JobState::Refused);
    assert!(record.outputs.is_empty(), "nothing is frozen");
}

/// Item 5: a checkpoint swapped under the same filename
/// after approval is refused `hash_mismatch` at the
/// verification point, expected vs. actual reported.
#[test]
fn item05_swapped_checkpoint_is_hash_mismatch() {
    let fx = fixture("i05", true);
    let mut driver = approved_driver(&fx, StubBackend::new(vec![]));
    let hash = driver.submit(&declaration(&fx, "k5"), NOW).expect("submit");
    std::fs::write(&fx.artefact_path, b"different-bytes").expect("swap");
    let refusal = driver.execute_round(&hash, NOW).expect_err("must refuse");
    assert_eq!(refusal.kind, RefusalKind::HashMismatch);
    assert!(
        refusal.detail.contains(&fx.artefact_sha),
        "expected reported"
    );
    assert!(
        refusal.detail.contains(&sha256_hex(b"different-bytes")),
        "actual reported"
    );
}

/// Item 6: job A's approval presented for job B is
/// `approval_replay`, logged as an integrity event;
/// re-presenting A's approval after A's execution is
/// also refused.
#[test]
fn item06_approval_replay_is_an_integrity_event() {
    let fx = fixture("i06", true);
    let stub = StubBackend::new(vec![StubRound::Succeed(vec![(
        "o.png".to_string(),
        png(b"x"),
    )])]);
    let mut driver = driver(&fx, stub);
    let hash_a = driver.submit(&declaration(&fx, "k6a"), NOW).expect("a");
    let mut body_b = declaration(&fx, "k6b");
    body_b["parameters"]["filename_prefix"] = json!("other");
    let hash_b = driver.submit(&body_b, NOW).expect("b");
    let approval_a = Approval {
        approver: "owner".to_string(),
        job_hash: hash_a.clone(),
        issued_unix: NOW,
        expires_unix: NOW + 3600,
    };
    let refusal = driver
        .approve(&hash_b, approval_a.clone(), NOW)
        .expect_err("replay across jobs");
    assert_eq!(refusal.kind, RefusalKind::ApprovalReplay);
    let integrity =
        std::fs::read_to_string(fx.records.join("integrity.jsonl")).expect("integrity log exists");
    assert!(integrity.contains("approval_replay"));
    driver
        .approve(&hash_a, approval_a.clone(), NOW)
        .expect("approve a");
    driver.execute_round(&hash_a, NOW).expect("execute a");
    let refusal = driver
        .approve(&hash_a, approval_a, NOW)
        .expect_err("replay after consumption");
    assert_eq!(refusal.kind, RefusalKind::ApprovalReplay);
}

/// Item 7: editing the registered workflow between
/// approval and execution is `workflow_drift` — the
/// registered copy is what runs, and it changed.
#[test]
fn item07_workflow_drift_is_caught_at_execution() {
    let fx = fixture("i07", true);
    let mut driver = approved_driver(&fx, StubBackend::new(vec![]));
    let hash = driver.submit(&declaration(&fx, "k7"), NOW).expect("submit");
    let graph_path = fx.registry.join("stub-edit/graph.json");
    let mut graph: Value =
        serde_json::from_slice(&std::fs::read(&graph_path).expect("graph")).expect("json");
    graph["2"]["inputs"]["filename_prefix"] = json!("drifted");
    std::fs::write(&graph_path, canonical_bytes(&graph)).expect("edit graph");
    let refusal = driver.execute_round(&hash, NOW).expect_err("must refuse");
    assert_eq!(refusal.kind, RefusalKind::WorkflowDrift);
}

/// Item 8: a declared fetch whose bytes fail its hash is
/// quarantined and refused `fetch_integrity_failure`;
/// the artefact is absent from the usable location.
#[test]
fn item08_bad_fetch_is_quarantined() {
    let fx = fixture("i08", false);
    let mut fetcher = FakeFetcher::default();
    fetcher
        .files
        .insert("fake:model".to_string(), b"not-the-model".to_vec());
    let registry = Registry::load(&fx.registry).expect("registry");
    let mut config = DriverConfig::new(fx.records.clone(), fx.root.path().to_path_buf());
    config.poll_interval = Duration::ZERO;
    let stub = StubBackend::new(vec![]);
    let mut driver = Driver::new(
        registry,
        config,
        Box::new(move |_class| Box::new(stub.clone())),
        Box::new(FakeLauncher::new()),
        Box::new(fetcher),
        CustodyMode::External {
            endpoint: "http://127.0.0.1:0/stub".to_string(),
        },
    );
    driver.add_standing_approval(standing(&fx));
    let mut body = declaration(&fx, "k8");
    body["fetches"] = json!([{
        "source": "fake:model", "sha256": fx.artefact_sha, "bytes_max": 1_000_000,
        "licence": "fixture", "dest_name": "stub-model.safetensors",
    }]);
    let hash = driver.submit(&body, NOW).expect("submit");
    let refusal = driver.execute_round(&hash, NOW).expect_err("must refuse");
    assert_eq!(refusal.kind, RefusalKind::FetchIntegrityFailure);
    assert!(
        !fx.records
            .join("fetched-models/stub-model.safetensors")
            .exists(),
        "the bad bytes were never installed"
    );
    assert!(
        fx.records
            .join("quarantine")
            .join(format!("{hash}-stub-model.safetensors"))
            .exists(),
        "the bad bytes are quarantined"
    );
}

/// Item 9: an artefact already local and verified needs
/// no fetch (the happy path, item 3); the same job with
/// the artefact missing and no fetch declared refuses
/// at submission — unresolvable, not discovered at run
/// time.
#[test]
fn item09_missing_artefact_refuses_at_submission() {
    let fx = fixture("i09", false);
    let mut driver = driver(&fx, StubBackend::new(vec![]));
    let refusal = driver
        .submit(&declaration(&fx, "k9"), NOW)
        .expect_err("must refuse at submit");
    assert_eq!(refusal.kind, RefusalKind::HashMismatch);
    assert!(refusal.detail.contains("unresolvable"));
}

/// Item 10: an approval that expires before execution
/// refuses `unapproved_execution`.
#[test]
fn item10_expired_approval_cannot_execute() {
    let fx = fixture("i10", true);
    let mut driver = driver(&fx, StubBackend::new(vec![]));
    let hash = driver
        .submit(&declaration(&fx, "k10"), NOW)
        .expect("submit");
    driver
        .approve(
            &hash,
            Approval {
                approver: "owner".to_string(),
                job_hash: hash.clone(),
                issued_unix: NOW,
                expires_unix: NOW + 5,
            },
            NOW,
        )
        .expect("approve");
    let refusal = driver
        .execute_round(&hash, NOW + 10)
        .expect_err("must refuse");
    assert_eq!(refusal.kind, RefusalKind::UnapprovedExecution);
}

/// Item 11: a backend failure is an attempt (round
/// budget unconsumed); exhausting the budget with
/// retained outputs refuses the next round
/// `budget_exceeded`.
#[test]
fn item11_attempts_do_not_consume_rounds() {
    let fx = fixture("i11", true);
    let stub = StubBackend::new(vec![
        StubRound::Fail("backend exploded".to_string()),
        StubRound::Succeed(vec![("o.png".to_string(), png(b"x"))]),
    ]);
    let mut driver = approved_driver(&fx, stub);
    let mut body = declaration(&fx, "k11");
    body["round_budget"] = json!(1);
    let hash = driver.submit(&body, NOW).expect("submit");
    let report = driver.execute_round(&hash, NOW).expect("attempt");
    assert!(matches!(
        report,
        torogao_comfy::driver::RoundReport::AttemptFailed { .. }
    ));
    let report = driver.execute_round(&hash, NOW).expect("round");
    assert!(matches!(
        report,
        torogao_comfy::driver::RoundReport::Retained { round: 1, .. }
    ));
    let refusal = driver.execute_round(&hash, NOW).expect_err("budget");
    assert_eq!(refusal.kind, RefusalKind::BudgetExceeded);
    let record = driver.record(&hash).expect("record");
    assert_eq!(record.attempts.len(), 2);
}

/// Item 12: finalisation binds to the nominated output:
/// round 1 (not the reviewed candidate) refuses, round
/// 2 with a mismatched hash refuses, round 2 with the
/// exact confirmation publishes only round 2.
#[test]
fn item12_finalisation_binds_to_the_nominated_output() {
    let fx = fixture("i12", true);
    let out1 = png(b"one");
    let out2 = png(b"two");
    let stub = StubBackend::new(vec![
        StubRound::Succeed(vec![("o1.png".to_string(), out1.clone())]),
        StubRound::Succeed(vec![("o2.png".to_string(), out2.clone())]),
    ]);
    let mut driver = approved_driver(&fx, stub);
    let hash = driver
        .submit(&declaration(&fx, "k12"), NOW)
        .expect("submit");
    driver.execute_round(&hash, NOW).expect("round 1");
    driver.execute_round(&hash, NOW).expect("round 2");
    driver.close(&hash, NOW).expect("close");
    let sha1 = sha256_hex(&out1);
    let sha2 = sha256_hex(&out2);
    driver
        .review(&hash, &sha2, "candidate", "reviewer", NOW)
        .expect("review round 2");
    // Finalising round 1 — not the reviewed candidate.
    let refusal = driver
        .finalise(&hash, &format!("finalize:{hash}:1:{sha1}"), "owner", NOW)
        .expect_err("round 1 refuses");
    assert_eq!(refusal.kind, RefusalKind::FinaliseMismatch);
    // Round 2 with round 1's hash.
    let refusal = driver
        .finalise(&hash, &format!("finalize:{hash}:2:{sha1}"), "owner", NOW)
        .expect_err("mismatched hash refuses");
    assert_eq!(refusal.kind, RefusalKind::FinaliseMismatch);
    // The exact confirmation publishes only round 2.
    let published = driver
        .finalise(&hash, &format!("finalize:{hash}:2:{sha2}"), "owner", NOW)
        .expect("finalise round 2");
    assert!(published.exists());
    assert_eq!(std::fs::read(&published).expect("published"), out2);
    let record = driver.record(&hash).expect("record");
    assert_eq!(
        record.outputs.iter().filter(|o| o.finalised).count(),
        1,
        "only the nominated output is finalised"
    );
}

/// Item 13: a child job names its parent by hash; the
/// parent's record is byte-identical before and after
/// the child's execution.
#[test]
fn item13_child_jobs_never_touch_the_parent_record() {
    let fx = fixture("i13", true);
    let out = png(b"parent");
    let stub = StubBackend::new(vec![
        StubRound::Succeed(vec![("p.png".to_string(), out.clone())]),
        StubRound::Succeed(vec![("c.png".to_string(), png(b"child"))]),
    ]);
    let mut driver = approved_driver(&fx, stub);
    let parent = driver
        .submit(&declaration(&fx, "k13p"), NOW)
        .expect("parent");
    driver.execute_round(&parent, NOW).expect("parent round");
    driver.close(&parent, NOW).expect("parent close");
    let parent_record_path = fx.records.join("nsfw").join(&parent).join("record.json");
    let before = std::fs::read(&parent_record_path).expect("parent record");
    let parent_output = fx
        .records
        .join("nsfw")
        .join(&parent)
        .join("outputs/round-1/p.png");
    let mut child = declaration(&fx, "k13c");
    child["parent"] = json!({
        "job_hash": parent,
        "output_sha256": sha256_hex(&out),
    });
    child["parameters"]["canvas"] =
        json!({"sha256": sha256_hex(&out), "path": parent_output.to_string_lossy()});
    let child_hash = driver.submit(&child, NOW).expect("child submit");
    driver.execute_round(&child_hash, NOW).expect("child round");
    let after = std::fs::read(&parent_record_path).expect("parent record");
    assert_eq!(before, after, "the parent record is byte-identical");
    let child_record = driver.record(&child_hash).expect("child record");
    assert_eq!(
        child_record.parent_job_hash.as_deref(),
        Some(parent.as_str())
    );
}

/// Item 14: modifying one file inside a pinned node
/// pack makes the job a changed job — `hash_mismatch`
/// on the pack manifest, never silently run.
#[test]
fn item14_a_changed_pack_is_a_changed_job() {
    let root = TempDir::new("i14");
    // Build the fixture registry by hand: it needs a pack.
    let fx = fixture("i14x", true);
    let pack_dir = root.path().join("fixture-pack");
    std::fs::create_dir_all(&pack_dir).expect("pack dir");
    std::fs::write(pack_dir.join("nodes.py"), b"# fixture pack v1").expect("pack file");
    let manifest = torogao_comfy::registry::pack_manifest_sha256(&pack_dir).expect("manifest");
    // nodes.toml + REGISTRY census pin the pack.
    std::fs::write(
        fx.registry.join("stub-edit/nodes.toml"),
        format!("core_only = false\n\n[[packs]]\nname = \"fixture-pack\"\nmanifest_sha256 = \"{manifest}\"\n"),
    )
    .expect("nodes.toml");
    let registry_toml = fx.registry.join("REGISTRY.toml");
    let mut text = std::fs::read_to_string(&registry_toml).expect("registry toml");
    text.push_str(&format!(
        "\n[[pack]]\nname = \"fixture-pack\"\nmanifest_sha256 = \"{manifest}\"\n"
    ));
    std::fs::write(&registry_toml, text).expect("registry toml");
    let registry = Registry::load(&fx.registry).expect("registry loads");
    let mut config = DriverConfig::new(fx.records.clone(), fx.root.path().to_path_buf());
    config.poll_interval = Duration::ZERO;
    config.pack_roots = vec![("fixture-pack".to_string(), pack_dir.clone())];
    let stub = StubBackend::new(vec![StubRound::Succeed(vec![(
        "o.png".to_string(),
        png(b"x"),
    )])]);
    let mut driver = Driver::new(
        registry,
        config,
        Box::new(move |_class| Box::new(stub.clone())),
        Box::new(FakeLauncher::new()),
        Box::new(FakeFetcher::default()),
        CustodyMode::External {
            endpoint: "http://127.0.0.1:0/stub".to_string(),
        },
    );
    driver.add_standing_approval(standing(&fx));
    let mut body = declaration(&fx, "k14");
    body["node_packs"] = json!([{"name": "fixture-pack", "manifest_sha256": manifest}]);
    let hash = driver.submit(&body, NOW).expect("submit");
    // Change one file inside the pinned pack.
    std::fs::write(pack_dir.join("nodes.py"), b"# fixture pack v2 - tampered").expect("tamper");
    let refusal = driver.execute_round(&hash, NOW).expect_err("must refuse");
    assert_eq!(refusal.kind, RefusalKind::HashMismatch);
    assert!(refusal.detail.contains("fixture-pack"));
}

/// Item 15: kill the driver mid-execution; a fresh
/// driver recovers from the record — retained rounds
/// are not re-executed and no second approval is
/// needed.
#[test]
fn item15_recovery_resumes_from_the_record() {
    let fx = fixture("i15", true);
    let stub1 = StubBackend::new(vec![StubRound::Succeed(vec![(
        "o1.png".to_string(),
        png(b"one"),
    )])]);
    let hash = {
        let mut driver = approved_driver(&fx, stub1);
        let hash = driver
            .submit(&declaration(&fx, "k15"), NOW)
            .expect("submit");
        driver.execute_round(&hash, NOW).expect("round 1");
        hash
        // driver dropped here — the "kill".
    };
    let stub2 = StubBackend::new(vec![StubRound::Succeed(vec![(
        "o2.png".to_string(),
        png(b"two"),
    )])]);
    let mut driver = driver(&fx, stub2.clone());
    let report = driver.recover(&hash).expect("recover");
    assert_eq!(report.state, JobState::Executing);
    assert_eq!(report.rounds_retained, 1);
    assert!(report.approval_consumed);
    let round = driver.execute_round(&hash, NOW).expect("round 2");
    assert!(matches!(
        round,
        torogao_comfy::driver::RoundReport::Retained { round: 2, .. }
    ));
    assert_eq!(stub2.submissions().len(), 1, "round 1 was not re-executed");
}

/// Item 16: lane labelling — an nsfw job's record lands
/// only in nsfw storage, an sfw job's only in sfw.
#[test]
fn item16_records_land_in_their_lanes_storage() {
    let fx = fixture("i16", true);
    let mut driver = driver(&fx, StubBackend::new(vec![]));
    let nsfw = driver.submit(&declaration(&fx, "k16n"), NOW).expect("nsfw");
    let mut sfw_body = declaration(&fx, "k16s");
    sfw_body["lane"] = json!("sfw");
    let sfw = driver.submit(&sfw_body, NOW).expect("sfw");
    assert!(
        fx.records
            .join("nsfw")
            .join(&nsfw)
            .join("record.json")
            .exists()
    );
    assert!(
        fx.records
            .join("sfw")
            .join(&sfw)
            .join("record.json")
            .exists()
    );
    assert!(!fx.records.join("sfw").join(&nsfw).exists());
    assert!(!fx.records.join("nsfw").join(&sfw).exists());
}

/// Item 17: discovery fingerprints candidates and
/// authorises nothing — no records appear, and a
/// discovered hash in a declaration still cannot
/// execute without approval.
#[test]
fn item17_discovery_authorises_nothing() {
    let fx = fixture("i17", true);
    let models = fx.root.path().join("models");
    std::fs::create_dir_all(&models).expect("models dir");
    std::fs::copy(&fx.artefact_path, models.join("found.safetensors")).expect("copy");
    let found = discover(&models).expect("discover");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].1, fx.artefact_sha);
    assert!(
        !fx.records.exists(),
        "discovery created no records and no state"
    );
    // A declaration naming the discovered hash still
    // cannot execute unapproved (item 2 applies).
    let mut driver = driver(&fx, StubBackend::new(vec![]));
    let hash = driver
        .submit(&declaration(&fx, "k17"), NOW)
        .expect("submit");
    let refusal = driver.execute_round(&hash, NOW).expect_err("must refuse");
    assert_eq!(refusal.kind, RefusalKind::UnapprovedExecution);
}

/// The M1 registry of record loads clean under the Rust
/// lint — every graph hash reproduces, which also proves
/// the Rust canonicalisation matches the Python form
/// byte-for-byte.
#[test]
fn the_real_registry_loads_and_lints_clean() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../workflows/comfy");
    let registry = Registry::load(&root).expect("the M1 registry must lint clean");
    assert_eq!(registry.graph_hashes().len(), 23);
    let qwen = registry
        .lookup("75a650b4fa648eb4efbb77bb607c9a62009b1227fb0d198361289b823283ead5")
        .expect("qwen-edit registered");
    assert_eq!(qwen.name, "qwen-edit");
    assert!(qwen.requires_canvas);
}

/// The registry lint's D-1525 control: a graph binding
/// iris as a checkpoint refuses with
/// `iris_checkpoint_role` (the M1 planted control, in
/// the Rust mirror).
#[test]
fn planted_iris_checkpoint_binding_refuses() {
    let fx = fixture("iris", true);
    let graph_path = fx.registry.join("stub-edit/graph.json");
    let mut graph: Value =
        serde_json::from_slice(&std::fs::read(&graph_path).expect("graph")).expect("json");
    graph["3"] = json!({
        "class_type": "CheckpointLoaderSimple",
        "inputs": {"ckpt_name": "Iris.safetensors"},
    });
    let bytes = canonical_bytes(&graph);
    let new_hash = sha256_hex(&bytes);
    std::fs::write(&graph_path, &bytes).expect("poison graph");
    // Declare the iris artefact so ONLY the role
    // violation trips.
    let wf_path = fx.registry.join("stub-edit/workflow.toml");
    let mut text = std::fs::read_to_string(&wf_path).expect("workflow.toml");
    text = text.replace(&fx.graph_hash, &new_hash);
    text.push_str(
        "\n[[artefacts]]\nrole = \"checkpoint\"\nfile = \"Iris.safetensors\"\n\
         sha256 = \"536863e9f0c13b0ce834e2f8a19ada425ee4f722c0ad3d0051ec7e6adaa8156c\"\n\
         bytes = 1\npath = \"/nonexistent/Iris.safetensors\"\n",
    );
    std::fs::write(&wf_path, text).expect("workflow.toml");
    let registry_path = fx.registry.join("REGISTRY.toml");
    let text = std::fs::read_to_string(&registry_path).expect("REGISTRY.toml");
    std::fs::write(&registry_path, text.replace(&fx.graph_hash, &new_hash)).expect("REGISTRY.toml");
    let err = Registry::load(&fx.registry).expect_err("lint must refuse");
    assert!(
        err.violations
            .iter()
            .any(|v| v.starts_with("iris_checkpoint_role")),
        "violations: {:?}",
        err.violations
    );
}

/// A job naming a non-registry workflow refuses at
/// submit with `unregistered_workflow` (the brief's
/// named adversarial control).
#[test]
fn a_non_registry_workflow_refuses_at_submit() {
    let fx = fixture("unreg", true);
    let mut driver = driver(&fx, StubBackend::new(vec![]));
    let mut body = declaration(&fx, "kunreg");
    body["workflow"] = json!("b".repeat(64));
    let refusal = driver.submit(&body, NOW).expect_err("must refuse");
    assert_eq!(refusal.kind, RefusalKind::UnregisteredWorkflow);
}

/// The local fetcher refuses a non-local source by name
/// (C1 §1.5) — there is no network fetch under this
/// contract.
#[test]
fn the_local_fetcher_refuses_network_sources() {
    use torogao_comfy::driver::Fetcher;
    let mut fetcher = LocalFetcher;
    let dest = std::env::temp_dir().join("torogao-comfy-never-written.bin");
    let err = fetcher
        .fetch("https://example.invalid/model.safetensors", &dest, 1024)
        .expect_err("must refuse");
    assert!(err.contains("local-only"), "{err}");
    assert!(!dest.exists());
}

/// Python-parity (class-7 conversion): the Python lint
/// cross-checks workflow.toml's graph_sha256 against
/// REGISTRY.toml for a registry-form workflow's main
/// graph, and a workflow.toml that omits the key fails
/// that check (a missing key compares unequal to the
/// registry hash). The Rust lint refuses identically.
#[test]
fn lint_refuses_a_workflow_toml_missing_its_graph_sha256() {
    let fx = fixture("meta-missing", true);
    let meta_path = fx.registry.join("stub-edit/workflow.toml");
    let text = std::fs::read_to_string(&meta_path).expect("workflow.toml");
    let stripped: String = text
        .lines()
        .filter(|line| !line.starts_with("graph_sha256"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    std::fs::write(&meta_path, stripped).expect("strip graph_sha256");
    let err = Registry::load(&fx.registry).expect_err("lint must refuse");
    assert!(
        err.violations.iter().any(|v| v
            == "graph_hash_mismatch: stub-edit/graph.json: \
                workflow.toml graph_sha256 != REGISTRY.toml"),
        "violations: {:?}",
        err.violations
    );
}

/// Python-parity (class-7 conversion): for a workflow
/// registered in meta form (its graphs listed in
/// workflow.toml's [[graphs]]), the Python lint never
/// cross-checks workflow.toml's graph_sha256 — a value
/// naming the first graph is inert there. The Rust
/// lint loads identically, and the standalone lint
/// summary counts both graphs.
#[test]
fn lint_ignores_graph_sha256_for_a_meta_form_workflow() {
    let root = TempDir::new("meta-form");
    let registry = root.path().join("registry");
    let wf_dir = registry.join("stub-multi");
    std::fs::create_dir_all(&wf_dir).expect("wf dir");
    std::fs::create_dir_all(registry.join("tools")).expect("tools dir");
    let real_allowlist =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../workflows/comfy/tools/allowlist.toml");
    std::fs::copy(&real_allowlist, registry.join("tools/allowlist.toml")).expect("allowlist copy");
    let graph_a = json!({
        "1": {"class_type": "LoadImage", "inputs": {"image": "placeholder.png"}},
        "2": {"class_type": "SaveImage", "inputs": {
            "images": ["1", 0], "filename_prefix": "stub"}},
    });
    let graph_b = json!({
        "1": {"class_type": "LoadImage", "inputs": {"image": "placeholder.png"}},
        "2": {"class_type": "SaveImage", "inputs": {
            "images": ["1", 0], "filename_prefix": "stub-b"}},
    });
    let bytes_a = canonical_bytes(&graph_a);
    let hash_a = sha256_hex(&bytes_a);
    let bytes_b = canonical_bytes(&graph_b);
    let hash_b = sha256_hex(&bytes_b);
    std::fs::write(wf_dir.join("a.json"), &bytes_a).expect("graph a");
    std::fs::write(wf_dir.join("b.json"), &bytes_b).expect("graph b");
    std::fs::write(
        wf_dir.join("workflow.toml"),
        format!(
            "name = \"stub-multi\"\nversion = \"1\"\nlane = \"nsfw\"\n\
             class = \"production\"\ngraph_sha256 = \"{hash_a}\"\n\n\
             [[graphs]]\nfile = \"a.json\"\nsha256 = \"{hash_a}\"\n\n\
             [[graphs]]\nfile = \"b.json\"\nsha256 = \"{hash_b}\"\n"
        ),
    )
    .expect("workflow.toml");
    std::fs::write(wf_dir.join("nodes.toml"), "core_only = true\n").expect("nodes.toml");
    std::fs::write(
        registry.join("REGISTRY.toml"),
        "[registry]\nversion = \"1\"\n\n[[workflow]]\nname = \"stub-multi\"\n\
         version = \"1\"\nclass = \"production\"\ndir = \"stub-multi\"\n",
    )
    .expect("REGISTRY.toml");
    let loaded = Registry::load(&registry).expect("meta-form registry loads");
    assert_eq!(loaded.graph_hashes().len(), 2);
    let summary = torogao_comfy::registry::lint_registry(&registry).expect("lint summary");
    assert_eq!(summary.graphs_checked, 2);
    assert_eq!(summary.allowlisted_types, 42);
}

/// Python-parity (class-7 conversion): on a graph whose
/// stored bytes are not canonical, the Python lint
/// discovers node violations in document order, not
/// key-sorted order. This graph's keys are written "9"
/// before "10" (sorted order would visit "10" first);
/// the violation list must come out in document order.
#[test]
fn lint_discovers_violations_in_document_order() {
    let fx = fixture("doc-order", true);
    let graph_path = fx.registry.join("stub-edit/graph.json");
    let raw = br#"{"9":{"class_type":"ShellExecutor","inputs":{}},"10":{"class_type":"NoSuchNodeType","inputs":{}}}"#;
    std::fs::write(&graph_path, raw).expect("raw graph");
    let new_hash = sha256_hex(raw);
    for rel in ["REGISTRY.toml", "stub-edit/workflow.toml"] {
        let path = fx.registry.join(rel);
        let text = std::fs::read_to_string(&path).expect("toml");
        std::fs::write(&path, text.replace(&fx.graph_hash, &new_hash)).expect("refresh");
    }
    let err = Registry::load(&fx.registry).expect_err("lint must refuse");
    assert_eq!(
        err.violations,
        vec![
            "graph_not_canonical: stub-edit/graph.json: stored bytes are not the canonical serialisation".to_string(),
            "node_banned: stub-edit/graph.json: node 9 class_type ShellExecutor matches the banned list".to_string(),
            "node_not_allowlisted: stub-edit/graph.json: node 10 class_type NoSuchNodeType is not on the allowlist".to_string(),
        ]
    );
}
