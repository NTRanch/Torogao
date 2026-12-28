//! The rig-engine service: job queue, subprocess steps and the
//! HTTP contract, ported line-for-line in behaviour from the
//! Python original (error strings included).

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

use crate::pyjson;
use crate::{base64_encode, gmtime_stamp, sha256_hex};

pub const ENGINE_ID: &str = "torogao-rig-engine/1";
pub const STEP_TIMEOUT_SECS: u64 = 1800;
// Renders are preview artefacts, never gate inputs. On this
// estate the GPU driver can wedge for hours (nvidia-smi in
// D-state); a render step is therefore bounded tightly and
// its failure degrades the job to "no stills", recorded in
// the result, instead of hanging the derivation.
pub const RENDER_TIMEOUT_SECS: u64 = 300;
const BLENDER_FLAGS: [&str; 5] = [
    "-b",
    "-Y",
    "--factory-startup",
    "--offline-mode",
    "-noaudio",
];

/// A step error in the Python `RuntimeError` class (job state
/// "error", message verbatim) vs any other failure, which the
/// Python worker reported as `TypeName: message`.
pub enum JobError {
    Runtime(String),
    Other(String),
}

impl JobError {
    fn runtime(msg: impl Into<String>) -> JobError {
        JobError::Runtime(msg.into())
    }
    fn report(&self) -> String {
        match self {
            JobError::Runtime(m) => m.clone(),
            JobError::Other(m) => m.clone(),
        }
    }
}

type JobResult<T> = Result<T, JobError>;

pub struct Config {
    pub home_dir: PathBuf,
    pub tools_dir: PathBuf,
    pub blender: String,
    pub port: u16,
}

fn expand_user(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(path)
}

impl Config {
    pub fn from_env() -> Config {
        let home_dir = std::env::var("TOROGAO_RIG_ENGINE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| expand_user("~/.local/share/torogao-rig-engine"));
        let tools_dir = std::env::var("TOROGAO_RIG_ENGINE_TOOLS")
            .map(PathBuf::from)
            .unwrap_or_else(|_| home_dir.join("tools"));
        let blender = std::env::var("TOROGAO_BLENDER").unwrap_or_else(|_| {
            expand_user("~/.cache/azoth/blender-official/blender-5.3.0-linux-x64/blender")
                .to_string_lossy()
                .into_owned()
        });
        let port: u16 = std::env::var("TOROGAO_RIG_ENGINE_PORT")
            .unwrap_or_else(|_| "8193".into())
            .parse()
            .expect("TOROGAO_RIG_ENGINE_PORT is an int");
        Config {
            home_dir,
            tools_dir,
            blender,
            port,
        }
    }
}

/// CPython `repr` of a string, as the Python f-strings used it.
fn py_repr(s: &str) -> String {
    let mut out = String::from("'");
    for c in s.chars() {
        match c {
            '\'' => out.push('\''),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

fn builder_for(family: &str) -> Option<&'static str> {
    match family {
        "party" => Some("build_character_party.py"),
        "torogao" | "lana" | "strobe" => Some("build_character.py"),
        _ => None,
    }
}

pub fn verify_tools_manifest(tools_dir: &Path) -> Vec<String> {
    let manifest = tools_dir.join("MANIFEST.sha256");
    let mut problems = Vec::new();
    let text = match std::fs::read_to_string(&manifest) {
        Ok(t) => t,
        Err(_) => {
            return vec![format!("tools manifest missing: {}", manifest.display())];
        }
    };
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        // Python: want, name = line.split(None, 1) — the name keeps
        // any trailing whitespace; the path is name.strip().lstrip("*")
        // and the messages use the raw name.
        let mut parts = line.splitn(2, |c: char| c.is_whitespace());
        let want = parts.next().unwrap_or("");
        let name = parts.next().unwrap_or("").trim_start();
        let rel = name.trim().trim_start_matches('*');
        let path = tools_dir.join(rel);
        if !path.exists() {
            problems.push(format!("tool missing: {name}"));
        } else if sha256_hex(&std::fs::read(&path).unwrap_or_default()) != want {
            problems.push(format!("tool hash mismatch: {name}"));
        }
    }
    problems
}

struct JobInner {
    state: String,
    result: Value,
    error: Option<String>,
}

pub struct Job {
    id: String,
    doc: Value,
    inner: Mutex<JobInner>,
    cancelled: AtomicBool,
    proc: Mutex<Option<u32>>,
}

impl Job {
    fn new(doc: Value) -> Job {
        Job {
            id: job_id(),
            doc,
            inner: Mutex::new(JobInner {
                state: "queued".into(),
                result: Value::Object(Map::new()),
                error: None,
            }),
            cancelled: AtomicBool::new(false),
            proc: Mutex::new(None),
        }
    }
    fn set_state(&self, state: &str) {
        self.inner.lock().unwrap().state = state.into();
    }
    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

fn job_id() -> String {
    // uuid4 hex, first 12 chars — from /dev/urandom.
    let mut buf = [0u8; 8];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        let _ = f.read_exact(&mut buf);
    } else {
        let t = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        buf = (t as u64).to_le_bytes();
    }
    let hex: String = buf.iter().map(|b| format!("{b:02x}")).collect();
    hex[..12].to_string()
}

struct App {
    cfg: Config,
    jobs: Mutex<HashMap<String, Arc<Job>>>,
    queue: mpsc::Sender<Arc<Job>>,
}

/// Run one subprocess step; honour interrupt.
fn run_step(
    job: &Job,
    argv: &[String],
    cwd: Option<&Path>,
    timeout_secs: u64,
) -> JobResult<String> {
    if job.is_cancelled() {
        return Err(JobError::runtime("cancelled"));
    }
    use std::os::unix::process::CommandExt;
    // Python merges the step's stderr into its stdout
    // (stderr=STDOUT); one shared file for both streams does
    // the same. (std::io::pipe would do it too, but it is
    // stable only since 1.87 and the workspace MSRV is 1.85.)
    static STEP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let log_path = std::env::temp_dir().join(format!(
        "torogao-rig-step-{}-{}.log",
        std::process::id(),
        STEP_SEQ.fetch_add(1, Ordering::SeqCst)
    ));
    let log_file =
        std::fs::File::create(&log_path).map_err(|e| JobError::Other(format!("OSError: {e}")))?;
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .stdout(Stdio::from(log_file.try_clone().expect("log file clone")))
        .stderr(Stdio::from(log_file))
        .process_group(0);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let mut child = cmd.spawn().map_err(|_| {
        JobError::Other(format!(
            "FileNotFoundError: [Errno 2] No such file or directory: '{}'",
            argv[0]
        ))
    })?;
    // The parent must not hold the step's merged pipe open, or
    // the reader thread never sees EOF (the Command owns the
    // parent-side Stdio handles until it is dropped).
    drop(cmd);
    *job.proc.lock().unwrap() = Some(child.id());
    let deadline = std::time::Instant::now() + Duration::from_secs(timeout_secs);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(JobError::runtime(format!(
                        "step timed out after {timeout_secs}s: {}",
                        argv[0]
                    )));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => break Err(JobError::Other(format!("OSError: {e}"))),
        }
    };
    *job.proc.lock().unwrap() = None;
    let out_bytes = std::fs::read(&log_path).unwrap_or_default();
    let _ = std::fs::remove_file(&log_path);
    let status = status?;
    if job.is_cancelled() {
        return Err(JobError::runtime("cancelled"));
    }
    let out = String::from_utf8_lossy(&out_bytes).into_owned();
    if !status.success() {
        let rc = status.code().unwrap_or(-1);
        let lines: Vec<&str> = out.lines().collect();
        let tail = lines[lines.len().saturating_sub(8)..].join("\n");
        return Err(JobError::runtime(format!(
            "step failed (rc={rc}): {}...\n{tail}",
            argv[..argv.len().min(3)].join(" ")
        )));
    }
    Ok(out)
}

fn blender_argv(app: &App, script_path: &Path, args: &[String]) -> Vec<String> {
    let mut argv = vec![app.cfg.blender.clone()];
    argv.extend(BLENDER_FLAGS.iter().map(|s| s.to_string()));
    argv.extend([
        "--python-exit-code".into(),
        "1".into(),
        "-P".into(),
        script_path.to_string_lossy().into_owned(),
        "--".into(),
    ]);
    argv.extend(args.iter().cloned());
    argv
}

fn blender_script(
    app: &App,
    job: &Job,
    script: &str,
    args: &[String],
    cwd: Option<&Path>,
    timeout_secs: u64,
) -> JobResult<String> {
    let path = app.cfg.tools_dir.join(script);
    run_step(job, &blender_argv(app, &path, args), cwd, timeout_secs)
}

fn read_json_file(path: &Path) -> JobResult<Value> {
    let text = std::fs::read_to_string(path).map_err(|_| {
        JobError::Other(format!(
            "FileNotFoundError: [Errno 2] No such file or directory: '{}'",
            path.display()
        ))
    })?;
    serde_json::from_str(&text).map_err(|e| JobError::Other(format!("JSONDecodeError: {e}")))
}

fn file_artefacts(paths: &[(String, PathBuf)]) -> JobResult<Value> {
    let mut stills = Vec::new();
    for (name, path) in paths {
        let data = std::fs::read(path).map_err(|e| JobError::Other(format!("OSError: {e}")))?;
        let mut entry = Map::new();
        entry.insert("filename".into(), Value::String(name.clone()));
        entry.insert("png_base64".into(), Value::String(base64_encode(&data)));
        stills.push(Value::Object(entry));
    }
    Ok(Value::Array(stills))
}

fn sorted_pngs(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".png") {
                files.push((name, entry.path()));
            }
        }
    }
    files.sort();
    files
}

fn do_derive(app: &App, job: &Job, workdir: &Path) -> JobResult<Value> {
    let doc = &job.doc;
    let record = doc.get("record").cloned().unwrap_or(Value::Null);
    let spec = doc
        .get("derived_spec")
        .cloned()
        .ok_or_else(|| JobError::Other("KeyError: 'derived_spec'".into()))?;
    let family = record
        .pointer("/rig/builder_family")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let builder_name = builder_for(&family)
        .ok_or_else(|| JobError::runtime(format!("unknown builder family {}", py_repr(&family))))?;
    let builder_path = app.cfg.tools_dir.join(builder_name);
    let builder_data =
        std::fs::read(&builder_path).map_err(|e| JobError::Other(format!("OSError: {e}")))?;
    let builder_sha = sha256_hex(&builder_data);

    let spec_path = workdir.join("spec.json");
    std::fs::write(&spec_path, pyjson::canonical_bytes(&spec))
        .map_err(|e| JobError::Other(format!("OSError: {e}")))?;

    let mut builds: HashMap<String, (PathBuf, PathBuf)> = HashMap::new();
    for twin in ["a", "b"] {
        let bdir = workdir.join(format!("build_{twin}"));
        std::fs::create_dir_all(&bdir).map_err(|e| JobError::Other(format!("OSError: {e}")))?;
        std::fs::copy(&spec_path, bdir.join("spec.json"))
            .map_err(|e| JobError::Other(format!("OSError: {e}")))?;
        // [BLENDER] + FLAGS + ["--python-exit-code", "1", "-P", builder, "--", bdir, "spec.json"]
        let mut argv = vec![app.cfg.blender.clone()];
        argv.extend(BLENDER_FLAGS.iter().map(|s| s.to_string()));
        argv.extend([
            "--python-exit-code".into(),
            "1".into(),
            "-P".into(),
            builder_path.to_string_lossy().into_owned(),
            "--".into(),
            bdir.to_string_lossy().into_owned(),
            "spec.json".into(),
        ]);
        run_step(job, &argv, None, STEP_TIMEOUT_SECS)?;
        let mut glbs = Vec::new();
        let mut blends = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&bdir) {
            for entry in rd.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.ends_with(".glb") {
                    glbs.push(name);
                } else if name.ends_with(".blend") {
                    blends.push(name);
                }
            }
        }
        if glbs.len() != 1 || blends.len() != 1 {
            return Err(JobError::runtime(format!(
                "twin {twin}: expected one .glb and one .blend, got {glbs:?} {blends:?}"
            )));
        }
        builds.insert(twin.into(), (bdir.join(&glbs[0]), bdir.join(&blends[0])));
    }

    let (glb_a, blend_a) = builds["a"].clone();
    let (glb_b, _) = builds["b"].clone();
    let glb_sha =
        sha256_hex(&std::fs::read(&glb_a).map_err(|e| JobError::Other(format!("OSError: {e}")))?);
    let twin_sha =
        sha256_hex(&std::fs::read(&glb_b).map_err(|e| JobError::Other(format!("OSError: {e}")))?);

    let battery_path = workdir.join("battery.json");
    blender_script(
        app,
        job,
        "measure_battery.py",
        &[
            glb_a.to_string_lossy().into_owned(),
            battery_path.to_string_lossy().into_owned(),
            "none".into(),
            "full".into(),
        ],
        None,
        STEP_TIMEOUT_SECS,
    )?;
    let census_path = workdir.join("census.json");
    run_step(
        job,
        &[
            "python3".into(),
            app.cfg
                .tools_dir
                .join("census_glb.py")
                .to_string_lossy()
                .into_owned(),
            glb_a.to_string_lossy().into_owned(),
            glb_b.to_string_lossy().into_owned(),
            census_path.to_string_lossy().into_owned(),
        ],
        None,
        STEP_TIMEOUT_SECS,
    )?;
    let stills_dir = workdir.join("stills");
    let prefix = record
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let stills_result = blender_script(
        app,
        job,
        "face_stills.py",
        &[
            blend_a.to_string_lossy().into_owned(),
            spec_path.to_string_lossy().into_owned(),
            stills_dir.to_string_lossy().into_owned(),
            prefix,
        ],
        None,
        RENDER_TIMEOUT_SECS,
    );
    let stills_error = match stills_result {
        Ok(_) => None,
        Err(e) => Some(e.report()),
    };
    let still_files = sorted_pngs(&stills_dir);

    // File the artefacts under the GLB hash for later pose
    // tests and previews.
    let art_dir = app.cfg.home_dir.join("artefacts").join(&glb_sha);
    std::fs::create_dir_all(&art_dir).map_err(|e| JobError::Other(format!("OSError: {e}")))?;
    for (src, dst) in [
        (&glb_a, "char.glb"),
        (&blend_a, "char.blend"),
        (&spec_path, "spec.json"),
    ] {
        std::fs::copy(src, art_dir.join(dst))
            .map_err(|e| JobError::Other(format!("OSError: {e}")))?;
    }
    std::fs::write(
        art_dir.join("record.json"),
        pyjson::canonical_bytes(&record),
    )
    .map_err(|e| JobError::Other(format!("OSError: {e}")))?;

    let glb_data = std::fs::read(&glb_a).map_err(|e| JobError::Other(format!("OSError: {e}")))?;
    let mut artifacts = Map::new();
    artifacts.insert("glb_base64".into(), Value::String(base64_encode(&glb_data)));
    artifacts.insert("stills".into(), file_artefacts(&still_files)?);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut result = Map::new();
    result.insert("battery".into(), read_json_file(&battery_path)?);
    result.insert("census".into(), read_json_file(&census_path)?);
    result.insert("glb_sha256".into(), Value::String(glb_sha));
    result.insert("twin_sha256".into(), Value::String(twin_sha));
    result.insert("builder_sha256".into(), Value::String(builder_sha));
    result.insert("derived_at".into(), Value::String(gmtime_stamp(now)));
    result.insert("artifacts".into(), Value::Object(artifacts));
    if let Some(err) = stills_error {
        result.insert("stills_error".into(), Value::String(err));
    }
    Ok(Value::Object(result))
}

fn gated_blend_for(app: &App, job: &Job) -> JobResult<(PathBuf, PathBuf)> {
    let record = job.doc.get("record").cloned().unwrap_or(Value::Null);
    let glb_sha = record
        .pointer("/rig/gated_glb_sha256")
        .and_then(Value::as_str)
        .map(str::to_string);
    let glb_sha = match glb_sha {
        Some(s) if !s.is_empty() => s,
        _ => return Err(JobError::runtime("record carries no gated GLB sha")),
    };
    let art_dir = app.cfg.home_dir.join("artefacts").join(&glb_sha);
    let blend = art_dir.join("char.blend");
    let spec = art_dir.join("spec.json");
    if !(blend.exists() && spec.exists()) {
        let head: String = glb_sha.chars().take(12).collect();
        return Err(JobError::runtime(format!(
            "no filed artefacts for gated GLB {head}..."
        )));
    }
    Ok((blend, spec))
}

fn do_pose(
    app: &App,
    job: &Job,
    workdir: &Path,
    morphs: &Value,
    prefix_suffix: &str,
) -> JobResult<Value> {
    let (blend, spec) = gated_blend_for(app, job)?;
    let morphs_path = workdir.join("morphs.json");
    std::fs::write(&morphs_path, pyjson::dumps(morphs))
        .map_err(|e| JobError::Other(format!("OSError: {e}")))?;
    let out_dir = workdir.join("stills");
    let record_id = job
        .doc
        .pointer("/record/id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let prefix = format!("{record_id}{prefix_suffix}");
    let stills_result = blender_script(
        app,
        job,
        "pose_render.py",
        &[
            blend.to_string_lossy().into_owned(),
            spec.to_string_lossy().into_owned(),
            morphs_path.to_string_lossy().into_owned(),
            out_dir.to_string_lossy().into_owned(),
            prefix,
        ],
        None,
        RENDER_TIMEOUT_SECS,
    );
    let stills_error = match stills_result {
        Ok(_) => None,
        Err(e) => Some(e.report()),
    };
    // pose_render writes result.json (the measurements)
    // before it renders; a wedged render must not eat them.
    let result = read_json_file(&out_dir.join("result.json"))?;
    let still_files = sorted_pngs(&out_dir);
    let mut artifacts = Map::new();
    artifacts.insert("stills".into(), file_artefacts(&still_files)?);
    let mut out = Map::new();
    out.insert(
        "measured_morphs".into(),
        result.get("measured").cloned().unwrap_or(Value::Null),
    );
    out.insert("artifacts".into(), Value::Object(artifacts));
    if let Some(err) = stills_error {
        out.insert("stills_error".into(), Value::String(err));
    }
    Ok(Value::Object(out))
}

fn execute(app: &App, job: &Job) -> JobResult<Value> {
    let doc = &job.doc;
    let record = doc
        .get("record")
        .cloned()
        .unwrap_or(Value::Object(Map::new()));
    // Defence in depth only: the facade has already verified
    // these hashes with the crate; a mismatch here means the
    // document changed hands wrongly.
    if doc.get("record_sha256").and_then(Value::as_str)
        != Some(sha256_hex(&pyjson::canonical_bytes(&record)).as_str())
    {
        return Err(JobError::runtime("record hash mismatch"));
    }
    let kind = doc.get("kind").and_then(Value::as_str).map(str::to_string);
    let workdir = app.cfg.home_dir.join("jobs").join(&job.id);
    std::fs::create_dir_all(&workdir).map_err(|e| JobError::Other(format!("OSError: {e}")))?;
    std::fs::write(workdir.join("doc.json"), pyjson::canonical_bytes(doc))
        .map_err(|e| JobError::Other(format!("OSError: {e}")))?;
    match kind.as_deref() {
        Some("derive") => {
            let spec = doc
                .get("derived_spec")
                .cloned()
                .ok_or_else(|| JobError::Other("KeyError: 'derived_spec'".into()))?;
            if doc.get("derived_spec_sha256").and_then(Value::as_str)
                != Some(sha256_hex(&pyjson::canonical_bytes(&spec)).as_str())
            {
                return Err(JobError::runtime("derived spec hash mismatch"));
            }
            let lock_status = record
                .pointer("/identity_lock/status")
                .and_then(Value::as_str)
                .unwrap_or("");
            if lock_status != "locked" {
                return Err(JobError::runtime(
                    "identity lock not held (adapter sanity check)",
                ));
            }
            do_derive(app, job, &workdir)
        }
        Some("pose-test") => {
            let morphs = doc
                .get("pose_morphs")
                .cloned()
                .unwrap_or(Value::Array(Vec::new()));
            do_pose(app, job, &workdir, &morphs, "-pose")
        }
        Some("preview-render") => {
            let morphs = record
                .get("expressions")
                .cloned()
                .unwrap_or(Value::Array(Vec::new()));
            do_pose(app, job, &workdir, &morphs, "-preview")
        }
        other => Err(JobError::runtime(match other {
            Some(k) => format!("unknown job kind {}", py_repr(k)),
            None => "unknown job kind None".to_string(),
        })),
    }
}

fn worker(app: Arc<App>, rx: mpsc::Receiver<Arc<Job>>) {
    while let Ok(job) = rx.recv() {
        if job.is_cancelled() {
            job.set_state("cancelled");
            continue;
        }
        job.set_state("running");
        match execute(&app, &job) {
            Ok(result) => {
                let mut inner = job.inner.lock().unwrap();
                inner.result = result;
                inner.state = if job.is_cancelled() {
                    "cancelled".into()
                } else {
                    "done".into()
                };
            }
            Err(JobError::Runtime(msg)) => {
                let mut inner = job.inner.lock().unwrap();
                inner.error = Some(msg);
                inner.state = if job.is_cancelled() {
                    "cancelled".into()
                } else {
                    "error".into()
                };
            }
            Err(JobError::Other(msg)) => {
                // the service reports, never dies
                let mut inner = job.inner.lock().unwrap();
                inner.error = Some(msg);
                inner.state = "error".into();
            }
        }
    }
}

fn reply(stream: &mut TcpStream, code: u16, obj: &Value) {
    let body = pyjson::dumps(obj);
    let reason = match code {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        _ => "Unknown",
    };
    let head = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

fn error_obj(msg: &str) -> Value {
    let mut m = Map::new();
    m.insert("error".into(), Value::String(msg.into()));
    Value::Object(m)
}

fn handle(app: &App, method: &str, path: &str, body: &[u8]) -> (u16, Value) {
    if method == "GET" && path == "/health" {
        let mut m = Map::new();
        m.insert("engine".into(), Value::String(ENGINE_ID.into()));
        m.insert("model_loaded".into(), Value::Bool(true));
        return (200, Value::Object(m));
    }
    if method == "GET" && path.starts_with("/jobs/") {
        let job_id = &path["/jobs/".len()..];
        let jobs = app.jobs.lock().unwrap();
        return match jobs.get(job_id) {
            None => (404, error_obj("no such job")),
            Some(job) => {
                let inner = job.inner.lock().unwrap();
                let mut out = Map::new();
                out.insert("state".into(), Value::String(inner.state.clone()));
                if let Value::Object(result) = &inner.result {
                    for (k, v) in result {
                        out.insert(k.clone(), v.clone());
                    }
                }
                if let Some(err) = &inner.error {
                    out.insert("error".into(), Value::String(err.clone()));
                }
                (200, Value::Object(out))
            }
        };
    }
    if method == "POST" && path == "/jobs" {
        let text = if body.is_empty() {
            "{}"
        } else {
            std::str::from_utf8(body).unwrap_or("")
        };
        let doc: Value = match serde_json::from_str(text) {
            Ok(v) => v,
            Err(e) => {
                return (400, error_obj(&format!("bad json: {e}")));
            }
        };
        let job = Arc::new(Job::new(doc));
        let id = job.id.clone();
        app.jobs.lock().unwrap().insert(id.clone(), job.clone());
        let _ = app.queue.send(job);
        let mut m = Map::new();
        m.insert("id".into(), Value::String(id));
        return (200, Value::Object(m));
    }
    if method == "POST" && path.starts_with("/jobs/") && path.ends_with("/interrupt") {
        let job_id = &path["/jobs/".len()..path.len() - "/interrupt".len()];
        let proc_pid = {
            let jobs = app.jobs.lock().unwrap();
            match jobs.get(job_id) {
                None => return (404, error_obj("no such job")),
                Some(job) => {
                    job.cancelled.store(true, Ordering::SeqCst);
                    *job.proc.lock().unwrap()
                }
            }
        };
        if let Some(pid) = proc_pid {
            // os.killpg(pid, 9): the step runs in its own process group.
            let _ = Command::new("kill")
                .args(["-9", &format!("-{pid}")])
                .status();
        }
        let mut m = Map::new();
        m.insert("interrupted".into(), Value::String(job_id.into()));
        return (200, Value::Object(m));
    }
    (404, error_obj("not found"))
}

fn handle_conn(app: Arc<App>, stream: TcpStream) {
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let mut stream = stream;
    loop {
        let mut request_line = String::new();
        match reader.read_line(&mut request_line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let request_line = request_line.trim().to_string();
        if request_line.is_empty() {
            continue;
        }
        let mut content_length = 0usize;
        let mut close_after = false;
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
            let line = line.trim();
            if line.is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.trim().eq_ignore_ascii_case("content-length") {
                    content_length = value.trim().parse().unwrap_or(0);
                }
                if name.trim().eq_ignore_ascii_case("connection")
                    && value.trim().eq_ignore_ascii_case("close")
                {
                    close_after = true;
                }
            }
        }
        let mut body = vec![0u8; content_length];
        if content_length > 0 && reader.read_exact(&mut body).is_err() {
            return;
        }
        let mut parts = request_line.split_whitespace();
        let method = parts.next().unwrap_or("").to_string();
        let path = parts.next().unwrap_or("").to_string();
        let (code, obj) = handle(&app, &method, &path, &body);
        reply(&mut stream, code, &obj);
        if close_after {
            return;
        }
    }
}

pub fn main() -> i32 {
    let cfg = Config::from_env();
    let problems = verify_tools_manifest(&cfg.tools_dir);
    if !problems.is_empty() {
        for p in &problems {
            eprintln!("torogao-rig-engine: {p}");
        }
        return 1;
    }
    let _ = std::fs::create_dir_all(cfg.home_dir.join("jobs"));
    let _ = std::fs::create_dir_all(cfg.home_dir.join("artefacts"));
    let (tx, rx) = mpsc::channel::<Arc<Job>>();
    let port = cfg.port;
    let tools_display = cfg.tools_dir.display().to_string();
    let app = Arc::new(App {
        cfg,
        jobs: Mutex::new(HashMap::new()),
        queue: tx,
    });
    {
        let app = app.clone();
        std::thread::spawn(move || worker(app, rx));
    }
    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("torogao-rig-engine: bind failed: {e}");
            return 1;
        }
    };
    println!("torogao-rig-engine: listening on 127.0.0.1:{port}, tools at {tools_display}");
    for stream in listener.incoming() {
        match stream {
            Ok(s) => {
                let app = app.clone();
                std::thread::spawn(move || handle_conn(app, s));
            }
            Err(_) => continue,
        }
    }
    0
}
