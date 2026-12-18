//! Generation front end — torogao-owned TRELLIS.2 via the
//! native runner (`trellis2-native/1`).
//!
//! Owner ruling (Matt, 2026-11-29 14:05 PT): any workflow
//! handled by ComfyUI for NSFW media is handled by torogao.
//! Tier B (2026-11-30) is what that means for the mesh
//! pipeline's generation step: the generator is the
//! torogao-owned stage-level runner pinned in this crate
//! (`tools/trellis2-native/trellis2_runner.py`), driving the
//! pinned upstream TRELLIS.2 tree directly. ComfyUI is out of
//! the generation path entirely — the crate's old embedded
//! workflow JSON and its HTTP transport were deleted in the
//! Phase 4 re-point. The output GLB goes straight to S0
//! intake (freeze + hash); there is no ad-hoc path around
//! this driver.
//!
//! Transport is a bounded subprocess ([`crate::proc`]): argv
//! is passed as separate values (never through a shell), and
//! the bounds the HTTP transport kept — the whole-generation
//! deadline and the output-size cap — are kept. The runner
//! writes the GLB and a JSON run record to paths this driver
//! chooses; the driver reads both back and trusts neither
//! blindly: the record's output hash must equal the hash of
//! the bytes actually received, and the record's runner hash
//! must equal the hash of the script file actually invoked.
//! The generation definition pinned in every generation
//! record is the triple (runner SHA-256, weights-manifest
//! SHA-256, upstream TRELLIS.2 commit) as reported by the run
//! record, composed under definition version
//! `trellis2-native/1`.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::error::{MeshfitError, Result};
use crate::hash::sha256_hex;
use crate::proc::run_bounded;

/// Generation definition version. The runner's run record
/// carries the same string as its `record_version`; a record
/// reporting anything else is refused.
pub const TRELLIS2_DEFINITION_VERSION: &str = "trellis2-native/1";

/// Whole-generation deadline (subprocess spawn to exit).
pub const GENERATION_DEADLINE_MS: u64 = 15 * 60 * 1000;

/// Output GLB size budget (a character GLB sits far below
/// this; the raw fixture decode was ~13 MB).
pub const OUTPUT_BYTES_MAX: usize = 512 * 1024 * 1024;

/// Environment variable naming the runner's Python
/// interpreter when `--trellis2-python` is not given.
pub const RUNNER_PYTHON_ENV: &str = "TRELLIS2_RUNNER_PYTHON";

/// A generation request: the locked design view (a filesystem
/// path — identity lock Step 0 governs which view this is),
/// fixed seeds, and the output prefix the run is recorded
/// under.
#[derive(Debug, Clone)]
pub struct GenerationRequest {
    /// Input image path (the locked design view).
    pub input_image: String,
    /// Seed for the structure stage.
    pub seed_structure: u64,
    /// Seed for the shape stages (LR and HR).
    pub seed_shape: u64,
    /// Output filename prefix for the generated GLB.
    pub output_prefix: String,
}

/// The pinned generation definition: what, exactly, produced
/// a donor. All three components are read from the runner's
/// run record; `runner_sha256` is additionally recomputed
/// from the invoked script file and must agree.
#[derive(Debug, Clone)]
pub struct GenerationDefinition {
    /// Definition version (`trellis2-native/1`).
    pub version: String,
    /// SHA-256 of the runner script that ran.
    pub runner_sha256: String,
    /// SHA-256 of the weights manifest the runner verified.
    pub weights_manifest_sha256: String,
    /// Upstream TRELLIS.2 commit the runner drove.
    pub trellis2_commit: String,
    /// SHA-256 over the version + the three components.
    pub definition_sha256: String,
}

/// Compose the definition hash from its components. The
/// composition is a plain newline-joined string, hashed once;
/// it is documented here so any record can be re-derived by
/// hand.
pub fn definition_sha256(
    version: &str,
    runner_sha256: &str,
    weights_manifest_sha256: &str,
    trellis2_commit: &str,
) -> String {
    sha256_hex(
        format!("{version}\n{runner_sha256}\n{weights_manifest_sha256}\n{trellis2_commit}")
            .as_bytes(),
    )
}

/// A completed generation: the raw GLB bytes (destined for
/// S0 intake, which freezes and hashes them), the file name
/// the runner wrote, the pinned definition, and the runner's
/// run record verbatim.
#[derive(Debug, Clone)]
pub struct GenerationOutput {
    /// The generated GLB bytes.
    pub glb_bytes: Vec<u8>,
    /// File name the runner wrote (base name of its output
    /// path, as recorded in the run record).
    pub output_filename: String,
    /// The pinned generation definition.
    pub definition: GenerationDefinition,
    /// The runner's JSON run record, verbatim.
    pub run_record: Value,
}

/// A runner driver bound to one runner script. Conditioning
/// is explicit: at most one of a precomputed cond fixture
/// (gate runs) or the gated DINOv3 intake directory
/// (production runs) may be set; with neither set the runner
/// itself refuses by name — this driver never substitutes
/// another encoder.
pub struct RunnerClient {
    python: String,
    runner_script: PathBuf,
    cond_fixture: Option<PathBuf>,
    dinov3_dir: Option<PathBuf>,
}

impl RunnerClient {
    /// Bind to a runner script path. The interpreter is
    /// `python3` unless `TRELLIS2_RUNNER_PYTHON` names one
    /// (see [`RunnerClient::with_python`]).
    pub fn new(runner_script: &str) -> Result<RunnerClient> {
        let path = PathBuf::from(runner_script);
        if !path.is_file() {
            return Err(MeshfitError::Generation {
                detail: format!("trellis2 runner script not found: {runner_script}"),
            });
        }
        let python = std::env::var(RUNNER_PYTHON_ENV)
            .ok()
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "python3".to_string());
        Ok(RunnerClient {
            python,
            runner_script: path,
            cond_fixture: None,
            dinov3_dir: None,
        })
    }

    /// Name the Python interpreter explicitly.
    pub fn with_python(mut self, python: &str) -> RunnerClient {
        self.python = python.to_string();
        self
    }

    /// Run around precomputed conditioning tensors (gate
    /// runs; the run record states `conditioning: "fixture"`
    /// and such a run is never a production run).
    pub fn with_cond_fixture(mut self, path: &str) -> RunnerClient {
        self.cond_fixture = Some(PathBuf::from(path));
        self
    }

    /// Run with the gated DINOv3 intake directory (production
    /// conditioning; the runner verifies its `intake-pin.json`
    /// before any GPU work).
    pub fn with_dinov3_dir(mut self, path: &str) -> RunnerClient {
        self.dinov3_dir = Some(PathBuf::from(path));
        self
    }
}

/// The runner's seed surface: the request's structure seed
/// drives sparse structure; the shape seed drives both shape
/// stages. Written to a params file the runner merges over
/// its estate defaults.
fn params_json(request: &GenerationRequest) -> Value {
    serde_json::json!({
        "seed_ss": request.seed_structure,
        "seed_shape_lr": request.seed_shape,
        "seed_shape_hr": request.seed_shape,
    })
}

/// Scratch directory for one run; removed on drop, pass or
/// fail — the GLB bytes and the record are read out before
/// the output is returned, so nothing of value lives here
/// past the call.
struct ScratchDir(PathBuf);

impl ScratchDir {
    fn create(prefix: &str) -> Result<ScratchDir> {
        let name = format!(
            "meshfit-trellis2-{}-{}",
            std::process::id(),
            sanitize(prefix)
        );
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).map_err(|err| MeshfitError::Generation {
            detail: format!("create scratch dir {}: {err}", dir.display()),
        })?;
        Ok(ScratchDir(dir))
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn sanitize(text: &str) -> String {
    text.chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

fn read_run_record(path: &Path) -> Option<Value> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn record_str<'a>(record: &'a Value, key: &str) -> Result<&'a str> {
    record
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| MeshfitError::Generation {
            detail: format!("runner record carries no string field {key}"),
        })
}

/// Extract a named refusal from a runner record, when the
/// record carries one.
fn refusal_detail(record: &Value) -> Option<String> {
    let refusal = record.get("refusal")?;
    let name = refusal.get("name")?.as_str()?;
    let detail = refusal.get("detail").and_then(Value::as_str).unwrap_or("");
    Some(format!("runner refused ({name}): {detail}"))
}

/// Run one generation end to end: invoke the runner as a
/// bounded subprocess, read back its GLB + run record, and
/// cross-check the record against the artefacts actually
/// received. The caller hands `glb_bytes` to S0 intake —
/// generation never writes pipeline state directly.
pub fn generate(client: &RunnerClient, request: &GenerationRequest) -> Result<GenerationOutput> {
    if client.cond_fixture.is_some() && client.dinov3_dir.is_some() {
        return Err(MeshfitError::Generation {
            detail: "cond fixture and DINOv3 intake are mutually exclusive conditioning sources"
                .to_string(),
        });
    }
    // The runner hash, recomputed from the script file this
    // driver is about to invoke — the run record must agree
    // or the record does not describe the run.
    let script_bytes =
        std::fs::read(&client.runner_script).map_err(|err| MeshfitError::Generation {
            detail: format!("read runner script: {err}"),
        })?;
    let runner_sha256_local = sha256_hex(&script_bytes);

    let scratch = ScratchDir::create(&request.output_prefix)?;
    let output_path = scratch.0.join("donor.glb");
    let record_path = scratch.0.join("run-record.json");
    let params_path = scratch.0.join("params.json");
    std::fs::write(
        &params_path,
        serde_json::to_vec(&params_json(request)).expect("params serialize"),
    )
    .map_err(|err| MeshfitError::Generation {
        detail: format!("write params file: {err}"),
    })?;

    let mut argv: Vec<String> = vec![
        client.python.clone(),
        client.runner_script.to_string_lossy().into_owned(),
        "--input".to_string(),
        request.input_image.clone(),
        "--output".to_string(),
        output_path.to_string_lossy().into_owned(),
        "--record".to_string(),
        record_path.to_string_lossy().into_owned(),
        "--params-json".to_string(),
        params_path.to_string_lossy().into_owned(),
    ];
    if let Some(fixture) = &client.cond_fixture {
        argv.push("--cond-fixture".to_string());
        argv.push(fixture.to_string_lossy().into_owned());
    }
    if let Some(dir) = &client.dinov3_dir {
        argv.push("--dinov3-dir".to_string());
        argv.push(dir.to_string_lossy().into_owned());
    }

    let outcome = run_bounded("trellis2-runner", &argv, GENERATION_DEADLINE_MS)?;
    let record = read_run_record(&record_path);
    match outcome.exit_code {
        Some(0) => {}
        Some(2) => {
            let detail = record.as_ref().and_then(refusal_detail).unwrap_or_else(|| {
                format!(
                    "runner refused without a readable record; stderr tail: {}",
                    stderr_tail(&outcome.stderr)
                )
            });
            return Err(MeshfitError::Generation { detail });
        }
        other => {
            let detail = record.as_ref().and_then(refusal_detail).unwrap_or_else(|| {
                format!(
                    "runner exited {other:?}; stderr tail: {}",
                    stderr_tail(&outcome.stderr)
                )
            });
            return Err(MeshfitError::Generation { detail });
        }
    }
    let record = record.ok_or_else(|| MeshfitError::Generation {
        detail: "runner exited 0 but wrote no readable run record".to_string(),
    })?;
    if record_str(&record, "status")? != "pass" {
        return Err(MeshfitError::Generation {
            detail: format!(
                "runner record status is not \"pass\": {}",
                record
                    .get("status")
                    .map(|v| v.to_string())
                    .unwrap_or_default()
            ),
        });
    }
    let record_version = record_str(&record, "record_version")?;
    if record_version != TRELLIS2_DEFINITION_VERSION {
        return Err(MeshfitError::Generation {
            detail: format!(
                "runner record version {record_version} != {TRELLIS2_DEFINITION_VERSION}"
            ),
        });
    }
    let runner_sha256 = record_str(&record, "runner_sha256")?;
    if runner_sha256 != runner_sha256_local {
        return Err(MeshfitError::Generation {
            detail: format!(
                "runner record hash {runner_sha256} != hash of the invoked script {runner_sha256_local}"
            ),
        });
    }
    let weights = record
        .get("weights")
        .ok_or_else(|| MeshfitError::Generation {
            detail: "runner record carries no weights verification".to_string(),
        })?;
    let weights_manifest_sha256 = weights
        .get("manifest_sha256")
        .and_then(Value::as_str)
        .ok_or_else(|| MeshfitError::Generation {
            detail: "runner record carries no weights manifest hash".to_string(),
        })?;
    let trellis2_commit = record_str(&record, "trellis2_commit")?;
    let output_record = record
        .get("output")
        .ok_or_else(|| MeshfitError::Generation {
            detail: "runner record carries no output census".to_string(),
        })?;
    let recorded_sha256 = output_record
        .get("sha256")
        .and_then(Value::as_str)
        .ok_or_else(|| MeshfitError::Generation {
            detail: "runner record carries no output hash".to_string(),
        })?;
    let recorded_path = output_record
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or("");
    let output_filename = Path::new(recorded_path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "donor.glb".to_string());

    let glb_bytes = std::fs::read(&output_path).map_err(|err| MeshfitError::Generation {
        detail: format!("read runner output GLB: {err}"),
    })?;
    if glb_bytes.len() > OUTPUT_BYTES_MAX {
        return Err(MeshfitError::TooLarge {
            what: "runner output GLB",
            limit: OUTPUT_BYTES_MAX,
            actual: glb_bytes.len(),
        });
    }
    let received_sha256 = sha256_hex(&glb_bytes);
    if received_sha256 != recorded_sha256 {
        return Err(MeshfitError::Generation {
            detail: format!(
                "runner output hash mismatch: record says {recorded_sha256}, bytes hash to {received_sha256}"
            ),
        });
    }

    let definition = GenerationDefinition {
        version: TRELLIS2_DEFINITION_VERSION.to_string(),
        runner_sha256: runner_sha256.to_string(),
        weights_manifest_sha256: weights_manifest_sha256.to_string(),
        trellis2_commit: trellis2_commit.to_string(),
        definition_sha256: definition_sha256(
            TRELLIS2_DEFINITION_VERSION,
            runner_sha256,
            weights_manifest_sha256,
            trellis2_commit,
        ),
    };
    Ok(GenerationOutput {
        glb_bytes,
        output_filename,
        definition,
        run_record: record,
    })
}

fn stderr_tail(stderr: &str) -> String {
    let tail: Vec<&str> = stderr.lines().rev().take(3).collect();
    tail.into_iter().rev().collect::<Vec<_>>().join(" | ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn request() -> GenerationRequest {
        GenerationRequest {
            input_image: "/locked/lana_fullbody.png".into(),
            seed_structure: 56,
            seed_shape: 42,
            output_prefix: "meshfit/lana".to_string(),
        }
    }

    #[test]
    fn params_map_request_seeds_onto_the_runner_surface() {
        let params = params_json(&request());
        assert_eq!(params["seed_ss"], json!(56));
        assert_eq!(params["seed_shape_lr"], json!(42));
        assert_eq!(params["seed_shape_hr"], json!(42));
    }

    #[test]
    fn definition_hash_is_stable_and_component_sensitive() {
        let runner = "a".repeat(64);
        let manifest = "b".repeat(64);
        let commit = "75fbf0183001ed9876c8dbb35de6b68552ee08bd";
        let first = definition_sha256(TRELLIS2_DEFINITION_VERSION, &runner, &manifest, commit);
        let again = definition_sha256(TRELLIS2_DEFINITION_VERSION, &runner, &manifest, commit);
        assert_eq!(first, again);
        assert_eq!(first.len(), 64);
        let other_runner = definition_sha256(
            TRELLIS2_DEFINITION_VERSION,
            &"c".repeat(64),
            &manifest,
            commit,
        );
        assert_ne!(first, other_runner);
        let other_commit = definition_sha256(
            TRELLIS2_DEFINITION_VERSION,
            &runner,
            &manifest,
            "0000000000000000000000000000000000000000",
        );
        assert_ne!(first, other_commit);
    }

    #[test]
    fn refusal_record_yields_its_name_and_detail() {
        let record = json!({
            "status": "refused",
            "refusal": {
                "name": "conditioning_unavailable",
                "detail": "no conditioning source",
            },
        });
        let detail = refusal_detail(&record).expect("refusal read");
        assert!(detail.contains("conditioning_unavailable"));
        assert!(detail.contains("no conditioning source"));
        let pass = json!({"status": "pass"});
        assert!(refusal_detail(&pass).is_none());
    }

    #[test]
    fn both_conditioning_sources_refuse_before_any_spawn() {
        let client = RunnerClient {
            python: "python3".to_string(),
            runner_script: PathBuf::from("/nonexistent/trellis2_runner.py"),
            cond_fixture: Some(PathBuf::from("cond.pt")),
            dinov3_dir: Some(PathBuf::from("intake")),
        };
        let err = generate(&client, &request()).expect_err("must refuse");
        assert!(err.to_string().contains("mutually exclusive"));
    }

    #[test]
    fn missing_runner_script_is_refused_at_bind() {
        assert!(RunnerClient::new("/nonexistent/trellis2_runner.py").is_err());
    }

    #[test]
    fn sanitize_keeps_path_safe_characters_only() {
        assert_eq!(sanitize("meshfit/lana x"), "meshfit_lana_x");
        assert_eq!(sanitize("a.b-c_d"), "a.b-c_d");
    }
}
