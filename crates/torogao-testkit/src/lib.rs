//! Shared support for the torogao testkit: a Python-`json.dumps`
//! compatible serializer (the fixture generators' outputs are
//! ground truth and must stay byte-identical), INP container
//! pack/unpack, and the harness check/run helpers.

pub mod pyjson;

use serde_json::Value;
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------- INP (P2 form)

/// Unpack the P2 INP form: payload JSON, `(type_byte, data)`
/// textures, and the trailing bytes after the TEX section.
/// The INP texture list: `(type_byte, data)` pairs.
pub type Textures = Vec<(u8, Vec<u8>)>;

pub fn unpack_inp(data: &[u8]) -> (Value, Textures, Vec<u8>) {
    assert_eq!(&data[0..8], b"TRNSRTS\0", "bad magic");
    let length = be32(&data[8..12]) as usize;
    let payload: Value = serde_json::from_slice(&data[12..12 + length]).expect("payload json");
    let mut rest = &data[12 + length..];
    assert_eq!(&rest[0..8], b"TEX_SECT", "no tex section");
    rest = &rest[8..];
    let count = be32(&rest[0..4]) as usize;
    rest = &rest[4..];
    let mut textures = Vec::new();
    for _ in 0..count {
        let ln = be32(&rest[0..4]) as usize;
        textures.push((rest[4], rest[5..5 + ln].to_vec()));
        rest = &rest[5 + ln..];
    }
    (payload, textures, rest.to_vec())
}

/// Pack the P2 INP form. The payload body is Python
/// `json.dumps(payload)` (default separators), matching the
/// Python generators byte for byte.
pub fn pack_inp(payload: &Value, textures: &Textures, tail: &[u8]) -> Vec<u8> {
    let body = pyjson::dumps_default(payload);
    let mut out = Vec::new();
    out.extend_from_slice(b"TRNSRTS\0");
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(body.as_bytes());
    out.extend_from_slice(b"TEX_SECT");
    out.extend_from_slice(&(textures.len() as u32).to_be_bytes());
    for (type_byte, data) in textures {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.push(*type_byte);
        out.extend_from_slice(data);
    }
    out.extend_from_slice(tail);
    out
}

pub fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

// ------------------------------------------------------- INP (raw-payload form)

/// The P3/P5 harness INP surgery form: the payload is carried as
/// raw bytes, the TEX section as one raw slice, and the EXT
/// sections as `(name, blob)` pairs.
pub struct RawInp {
    pub payload: Vec<u8>,
    pub tex_part: Vec<u8>,
    pub sections: Vec<(String, Vec<u8>)>,
}

pub fn read_inp(path: &str) -> RawInp {
    let data = std::fs::read(path).expect("read inp");
    assert_eq!(&data[0..8], b"TRNSRTS\0", "bad magic");
    let plen = be32(&data[8..12]) as usize;
    let payload = data[12..12 + plen].to_vec();
    let mut at = 12 + plen;
    assert_eq!(&data[at..at + 8], b"TEX_SECT", "no tex section");
    let tex_start = at;
    at += 8;
    let count = be32(&data[at..at + 4]) as usize;
    at += 4;
    for _ in 0..count {
        let ln = be32(&data[at..at + 4]) as usize;
        at += 4 + 1 + ln;
    }
    let tex_part = data[tex_start..at].to_vec();
    let mut sections = Vec::new();
    if at < data.len() {
        assert_eq!(&data[at..at + 8], b"EXT_SECT", "trailing garbage");
        at += 8;
        let n = be32(&data[at..at + 4]) as usize;
        at += 4;
        for _ in 0..n {
            let nl = be32(&data[at..at + 4]) as usize;
            at += 4;
            let name = String::from_utf8(data[at..at + nl].to_vec()).expect("section name");
            at += nl;
            let dl = be32(&data[at..at + 4]) as usize;
            at += 4;
            sections.push((name, data[at..at + dl].to_vec()));
            at += dl;
        }
    }
    RawInp {
        payload,
        tex_part,
        sections,
    }
}

pub fn write_inp(path: &str, payload: &[u8], tex_part: &[u8], sections: &[(String, Vec<u8>)]) {
    let mut out = Vec::new();
    out.extend_from_slice(b"TRNSRTS\0");
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    out.extend_from_slice(tex_part);
    if !sections.is_empty() {
        out.extend_from_slice(b"EXT_SECT");
        out.extend_from_slice(&(sections.len() as u32).to_be_bytes());
        for (name, blob) in sections {
            let nb = name.as_bytes();
            out.extend_from_slice(&(nb.len() as u32).to_be_bytes());
            out.extend_from_slice(nb);
            out.extend_from_slice(&(blob.len() as u32).to_be_bytes());
            out.extend_from_slice(blob);
        }
    }
    std::fs::write(path, out).expect("write inp");
}

pub const TOROGAO_EXT: &str = "io.ntranch.torogao";

pub fn ext_of(sections: &[(String, Vec<u8>)]) -> Option<Value> {
    for (name, blob) in sections {
        if name == TOROGAO_EXT {
            return serde_json::from_slice(blob).ok();
        }
    }
    None
}

pub fn with_ext(sections: &[(String, Vec<u8>)], ext: &Value) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut done = false;
    for (name, blob) in sections {
        if name == TOROGAO_EXT {
            out.push((name.clone(), pyjson::dumps_default(ext).into_bytes()));
            done = true;
        } else {
            out.push((name.clone(), blob.clone()));
        }
    }
    if !done {
        out.push((
            TOROGAO_EXT.to_string(),
            pyjson::dumps_default(ext).into_bytes(),
        ));
    }
    out
}

// ---------------------------------------------------------------- subprocess

pub struct ProcOut {
    pub rc: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Run a command to completion with a timeout (the Python
/// harnesses used `subprocess.run(..., timeout=N)`).
pub fn run_cmd(prog: &str, args: &[String], env: &[(String, String)], timeout_s: u64) -> ProcOut {
    let mut cmd = Command::new(prog);
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().unwrap_or_else(|e| panic!("spawn {prog}: {e}"));
    // Drain both pipes on threads while waiting: a child that
    // fills a pipe buffer (registry-dump is >64 KiB) would
    // otherwise block on write and never exit.
    let mut out_pipe = child.stdout.take().expect("stdout pipe");
    let out_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = out_pipe.read_to_end(&mut buf);
        buf
    });
    let mut err_pipe = child.stderr.take().expect("stderr pipe");
    let err_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = err_pipe.read_to_end(&mut buf);
        buf
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait().expect("try_wait") {
            Some(s) => break s,
            None => {
                if start.elapsed() > Duration::from_secs(timeout_s) {
                    let _ = child.kill();
                    panic!("command timed out after {timeout_s}s: {prog} {args:?}");
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    };
    let stdout = out_thread.join().unwrap_or_default();
    let stderr = err_thread.join().unwrap_or_default();
    ProcOut {
        rc: status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    }
}

pub fn sha256_file(path: &str) -> String {
    use sha2::Digest;
    let data = std::fs::read(path).expect("read for sha256");
    let digest = sha2::Sha256::digest(&data);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_bytes(data: &[u8]) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(data);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Read a whole stdin/stdout stream of a spawned server process
/// one line at a time is done by the callers with `BufRead`.
pub fn read_all<R: Read>(mut r: R) -> String {
    let mut s = String::new();
    let _ = r.read_to_string(&mut s);
    s
}

// ---------------------------------------------------------------- check tally

/// The P3/P4/P5 check style: `  ok  name` / `FAIL  name  detail`.
#[derive(Default)]
pub struct Tally {
    pub checks: usize,
    pub failures: Vec<String>,
}

impl Tally {
    pub fn check(&mut self, name: &str, cond: bool, detail: &str) {
        self.checks += 1;
        if cond {
            println!("  ok  {name}");
        } else {
            println!("FAIL  {name}  {detail}");
            self.failures.push(name.to_string());
        }
    }

    /// Python `run(cli, args, expect_rc)`: run, and when an
    /// expected exit code is given, record it as a check.
    pub fn run(&mut self, cli: &str, args: &[&str], expect_rc: Option<i32>) -> ProcOut {
        self.run_env(cli, args, expect_rc, &[])
    }

    pub fn run_env(
        &mut self,
        cli: &str,
        args: &[&str],
        expect_rc: Option<i32>,
        env: &[(String, String)],
    ) -> ProcOut {
        let owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let proc = run_cmd(cli, &owned, env, 600);
        if let Some(want) = expect_rc {
            self.check(
                &format!("rc {} == {}", args.first().copied().unwrap_or(""), want),
                proc.rc == want,
                &format!(
                    "got {}; stderr={}",
                    proc.rc,
                    proc.stderr.chars().take(300).collect::<String>()
                ),
            );
        }
        proc
    }

    /// Python `run_json`: parse stdout as JSON; a parse failure is
    /// itself a failed check and yields an empty object.
    pub fn run_json(&mut self, cli: &str, args: &[&str], expect_rc: Option<i32>) -> Value {
        self.run_json_env(cli, args, expect_rc, &[])
    }

    pub fn run_json_env(
        &mut self,
        cli: &str,
        args: &[&str],
        expect_rc: Option<i32>,
        env: &[(String, String)],
    ) -> Value {
        let proc = self.run_env(cli, args, expect_rc, env);
        match serde_json::from_str::<Value>(&proc.stdout) {
            Ok(v) => v,
            Err(_) => {
                self.check(
                    &format!("json output of {}", args.first().copied().unwrap_or("")),
                    false,
                    &format!(
                        "stdout={} stderr={}",
                        proc.stdout.chars().take(300).collect::<String>(),
                        proc.stderr.chars().take(300).collect::<String>()
                    ),
                );
                Value::Object(Default::default())
            }
        }
    }
}

/// Value helpers mirroring the Python harnesses' tolerant `.get`
/// chains.
pub fn get<'a>(v: &'a Value, key: &str) -> &'a Value {
    static NULL: Value = Value::Null;
    v.get(key).unwrap_or(&NULL)
}

pub fn as_str(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

pub fn as_f64(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

pub fn arr(v: &Value) -> &[Value] {
    v.as_array().map(|a| a.as_slice()).unwrap_or(&[])
}

pub fn load_json(path: &str) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {path}: {e}"))
}

pub fn save_json_default(path: &str, v: &Value) {
    std::fs::write(path, pyjson::dumps_default(v)).expect("write json");
}

/// Python `json.dump(doc, fh)` with no indent, then nothing else
/// (the harnesses use bare `json.dump(..., open(p, "w"))`).
pub fn save_json_compact_separators(path: &str, v: &Value) {
    save_json_default(path, v);
}
