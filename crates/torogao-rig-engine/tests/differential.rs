//! Differential tests against ground truth captured from the
//! Python original (`rig_engine.py`) BEFORE the port — see the
//! lane GT directory (env KC3_GT_DIR). Without the env var the
//! tests skip, and a green run is not a differential pass.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

use serde_json::{Map, Value};
use torogao_rig_engine::pyjson::canonical_bytes;
use torogao_rig_engine::{service::verify_tools_manifest, sha256_hex};

fn gt_dir() -> Option<PathBuf> {
    std::env::var_os("KC3_GT_DIR").map(PathBuf::from)
}

fn load(dir: &std::path::Path, name: &str) -> Value {
    let text = std::fs::read_to_string(dir.join(name)).expect("gt file readable");
    serde_json::from_str(&text).expect("gt file parses")
}

fn f(f: f64) -> Value {
    serde_json::Number::from_f64(f)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

/// The exact value battery the GT generator fed to the Python
/// `canonical_bytes` (gen_gt.py).
fn canon_cases() -> Vec<(&'static str, Value)> {
    let mut nested_b = Map::new();
    nested_b.insert(
        "b".into(),
        Value::Array(vec![
            Value::from(1),
            f(2.5),
            f(-0.0),
            f(0.1),
            f(1e16),
            f(1e-7),
            Value::from(123456789012345678i64),
            Value::Bool(true),
            Value::Bool(false),
            Value::Null,
            Value::String("héllo\n\"x\"".into()),
        ]),
    );
    nested_b.insert(
        "a".into(),
        serde_json::json!({"z": 1, "y": [std::f64::consts::PI]}),
    );
    let floats = Value::Array(vec![
        f(1.0),
        f(-2.0),
        f(0.5),
        f(1e15),
        f(9999999999999998.0),
        f(1e16),
        f(1e20),
        f(1.5e-7),
        f(2.5e300),
        f(5e-324),
        f(f64::INFINITY),
        f(f64::NEG_INFINITY),
        f(f64::NAN),
        f(1.0 / 3.0),
        f(2.0 / 3.0),
    ]);
    let ints = Value::Array(vec![
        Value::from(0),
        Value::from(-1),
        Value::from(9007199254740993i64),
        Value::from(i64::MIN),
    ]);
    let strings = Value::Array(vec![
        Value::String("".into()),
        Value::String("a".into()),
        Value::String("é".into()),
        Value::String("\u{1}".into()),
        Value::String("tab\t".into()),
    ]);
    let empty = Value::Array(vec![
        Value::Object(Map::new()),
        Value::Array(vec![]),
        Value::String("".into()),
    ]);
    let record_like = serde_json::json!({
        "id": "char-1",
        "rig": {"builder_family": "party", "gated_glb_sha256": "ab".repeat(32)},
        "identity_lock": {"status": "locked"},
        "expressions": [{"name": "smile", "weight": 0.75}],
    });
    vec![
        ("nested", Value::Object(nested_b)),
        ("floats", floats),
        ("ints", ints),
        ("strings", strings),
        ("empty", empty),
        ("record_like", record_like),
    ]
}

#[test]
fn canonical_bytes_match_python() {
    let Some(dir) = gt_dir() else { return };
    let gt = load(&dir, "rig-canon.json");
    for (name, value) in canon_cases() {
        let bytes = canonical_bytes(&value);
        let want = &gt[name];
        assert_eq!(
            String::from_utf8(bytes.clone()).unwrap(),
            want["bytes"].as_str().unwrap(),
            "canonical bytes differ for {name}"
        );
        assert_eq!(
            sha256_hex(&bytes),
            want["sha256"].as_str().unwrap(),
            "canonical sha differs for {name}"
        );
    }
}

#[test]
fn manifest_cases_match_python() {
    let Some(dir) = gt_dir() else { return };
    let gt = load(&dir, "rig-manifest-gt.json");
    for (case, sub) in [
        ("missing_manifest", "empty"),
        ("mixed", "mixed"),
        ("ok", "ok"),
    ] {
        let problems = verify_tools_manifest(&dir.join("manifest-cases").join(sub));
        let got: Vec<Value> = problems.iter().map(|p| Value::String(p.clone())).collect();
        assert_eq!(Value::Array(got), gt[case], "manifest case {case}");
    }
}

struct Server {
    child: Child,
    port: u16,
}

fn start_server(gt: &std::path::Path) -> Server {
    let home = gt.join("fakehome-rs");
    let tools = home.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    std::fs::copy(gt.join("fakehome/tools/dummy.py"), tools.join("dummy.py")).unwrap();
    std::fs::copy(
        gt.join("fakehome/tools/MANIFEST.sha256"),
        tools.join("MANIFEST.sha256"),
    )
    .unwrap();
    let port = 18293;
    let child = Command::new(env!("CARGO_BIN_EXE_torogao-rig-engine"))
        .env("TOROGAO_RIG_ENGINE_HOME", &home)
        .env("TOROGAO_RIG_ENGINE_TOOLS", &tools)
        .env("TOROGAO_RIG_ENGINE_PORT", port.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("server starts");
    let server = Server { child, port };
    for _ in 0..50 {
        if req(&server, "GET", "/health", None).is_ok() {
            return server;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("server did not come up");
}

fn req(
    server: &Server,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> std::io::Result<(u16, String)> {
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", server.port))?;
    let body = body.unwrap_or("");
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes())?;
    // Read the head, then exactly Content-Length body bytes
    // (the connection stays open for keep-alive otherwise).
    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    let head_end = loop {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            panic!("connection closed mid-head");
        }
        raw.extend_from_slice(&buf[..n]);
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
    };
    let head = String::from_utf8_lossy(&raw[..head_end]).into_owned();
    let status: u16 = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let len: usize = head
        .lines()
        .find_map(|l| {
            l.to_ascii_lowercase()
                .strip_prefix("content-length:")
                .and_then(|v| v.trim().parse().ok())
        })
        .unwrap_or(0);
    while raw.len() < head_end + len {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
    }
    let body = String::from_utf8_lossy(&raw[head_end..head_end + len]).into_owned();
    Ok((status, body))
}

fn req_json(server: &Server, method: &str, path: &str, body: Option<String>) -> (u16, Value) {
    let (status, text) = req(server, method, path, body.as_deref()).expect("request works");
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

#[test]
fn http_surface_matches_python() {
    let Some(dir) = gt_dir() else { return };
    let gt = load(&dir, "rig-http-gt.json");
    let mut server = start_server(&dir);
    // health / not-found / unknown job: full body equality with GT
    for (key, method, path) in [
        ("health", "GET", "/health"),
        ("notfound", "GET", "/nope"),
        ("nojob", "GET", "/jobs/deadbeef0000"),
        ("interrupt_nojob", "POST", "/jobs/deadbeef0000/interrupt"),
    ] {
        let body = if method == "POST" {
            Some("{}".to_string())
        } else {
            None
        };
        let (status, value) = req_json(&server, method, path, body);
        let want_status = gt[key][0].as_u64().unwrap() as u16;
        assert_eq!(status, want_status, "{key} status");
        assert_eq!(value, gt[key][1], "{key} body");
    }
    // job with a bad record hash -> error state, exact message
    let (_, posted) = req_json(
        &server,
        "POST",
        "/jobs",
        Some(serde_json::json!({"record": {"id": "x"}, "record_sha256": "0".repeat(64), "kind": "derive"}).to_string()),
    );
    let jid = posted["id"].as_str().expect("job id").to_string();
    let job = poll_job(&server, &jid);
    assert_eq!(job, gt["job_mismatch"], "record hash mismatch job");
    // unknown kind with the correct hash (hash from the Rust
    // canonical bytes — the differential itself)
    let record = serde_json::json!({"id": "y", "rig": {}, "identity_lock": {"status": "locked"}});
    let hash = sha256_hex(&canonical_bytes(&record));
    let (_, posted) = req_json(
        &server,
        "POST",
        "/jobs",
        Some(
            serde_json::json!({"record": record, "record_sha256": hash, "kind": "bogus"})
                .to_string(),
        ),
    );
    let job = poll_job(&server, posted["id"].as_str().unwrap());
    assert_eq!(job, gt["job_unknown_kind"], "unknown kind job");
    // pose-test without a gated sha
    let (_, posted) = req_json(
        &server,
        "POST",
        "/jobs",
        Some(serde_json::json!({"record": record, "record_sha256": hash, "kind": "pose-test", "pose_morphs": []}).to_string()),
    );
    let job = poll_job(&server, posted["id"].as_str().unwrap());
    assert_eq!(job, gt["job_pose_nogated"], "pose no-gated job");
    // bad json: status + the "bad json: " prefix are the contract;
    // the parser detail after the prefix is serde_json's wording,
    // not CPython's (named difference).
    let (status, text) = req(&server, "POST", "/jobs", Some("{bad json")).unwrap();
    assert_eq!(status, 400);
    assert!(text.contains("\"bad json: "), "bad json body: {text}");
    server.child.kill().unwrap();
}

fn poll_job(server: &Server, jid: &str) -> Value {
    for _ in 0..50 {
        let (_, job) = req_json(server, "GET", &format!("/jobs/{jid}"), None);
        if ["done", "error", "cancelled"].contains(&job["state"].as_str().unwrap_or("")) {
            return job;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("job did not settle");
}
