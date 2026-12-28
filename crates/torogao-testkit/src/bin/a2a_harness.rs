//! A2A harness for `torogao-cli a2a` (Torogao P1.5 gate).
//! Rust port of `tests/harness/p15/a2a_harness.py`.
//!
//! Starts the surface on a loopback port and exercises:
//! GET the Agent Card (skills must equal the tool registry,
//! straight from `registry-dump`), one task round-trip
//! (message/send -> tasks/get) running validate on the rich
//! fixture, a failing task (missing project), unknown tool,
//! unknown task, tasks/cancel on a terminal task, bad JSON,
//! and an unknown route.
//!
//! Usage: a2a-harness <torogao-cli-binary> <fixtures-dir> <work-dir> <port>
//! Exit code 0 = all checks pass.
//!
//! HTTP goes through the system `curl` (the Python used urllib);
//! requests and assertions are unchanged.

use serde_json::{Value, json};
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use torogao_testkit::{arr, as_str, get, pyjson, run_cmd};

const TIMEOUT_S: u64 = 60;
static CALL_SEQ: AtomicUsize = AtomicUsize::new(0);

/// (status, body); status 0 on a transport error, as urllib
/// raising in the Python maps to "no response yet" in the
/// wait loop and to a failed check elsewhere.
fn http(method: &str, url: &str, body: Option<&[u8]>) -> (u32, String) {
    let seq = CALL_SEQ.fetch_add(1, Ordering::SeqCst);
    let tmp = std::env::temp_dir().join(format!("a2a-harness-{}-{seq}", std::process::id()));
    let body_path = tmp.with_extension("body");
    let mut cmd = Command::new("curl");
    cmd.args([
        "-s",
        "-o",
        body_path.to_str().expect("tmp path"),
        "-w",
        "%{http_code}",
        "-X",
        method,
        "--max-time",
        &TIMEOUT_S.to_string(),
    ]);
    if let Some(b) = body {
        let req_path = tmp.with_extension("req");
        std::fs::write(&req_path, b).expect("write request body");
        cmd.args(["-H", "Content-Type: application/json", "--data-binary"]);
        cmd.arg(format!("@{}", req_path.display()));
    }
    cmd.arg(url);
    let out = match cmd.output() {
        Ok(o) => o,
        Err(_) => return (0, String::new()),
    };
    let status: u32 = String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .unwrap_or(0);
    let text = std::fs::read_to_string(&body_path).unwrap_or_default();
    let _ = std::fs::remove_file(&body_path);
    (status, text)
}

struct Checks {
    failures: Vec<String>,
}

impl Checks {
    fn check(&mut self, name: &str, cond: bool, detail: &str) {
        if cond {
            println!("[PASS] {name}");
        } else {
            println!(
                "[FAIL] {name}{}",
                if detail.is_empty() {
                    String::new()
                } else {
                    format!(" -- {detail}")
                }
            );
            self.failures.push(name.to_string());
        }
    }
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let (binary, fixtures, work) = (&args[1], &args[2], &args[3]);
    let port: u32 = if args.len() > 4 {
        args[4].parse().expect("port")
    } else {
        8377
    };
    let base = format!("http://127.0.0.1:{port}");
    let rich = format!("{fixtures}/rich.inx");
    let mut checks = Checks {
        failures: Vec::new(),
    };
    let mut transcript: Vec<String> = Vec::new();

    let dump = run_cmd(binary, &["registry-dump".to_string()], &[], TIMEOUT_S);
    let registry: Value = serde_json::from_str(&dump.stdout).expect("registry-dump json");
    let reg_tools: Vec<Value> = arr(get(&registry, "tools")).to_vec();
    let reg_names: Vec<&str> = reg_tools.iter().map(|t| as_str(get(t, "name"))).collect();

    let mut proc = Command::new(binary)
        .args(["a2a", "--port", &port.to_string()])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn a2a server");
    let mut server_out = proc.stdout.take().expect("server stdout");
    let drain = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = server_out.read_to_string(&mut s);
        s
    });

    let mut early_exit = false;
    'body: {
        // Wait for the listener.
        let mut card: Option<Value> = None;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(TIMEOUT_S);
        while std::time::Instant::now() < deadline {
            let (status, text) = http("GET", &format!("{base}/.well-known/agent-card.json"), None);
            if status == 200 {
                if let Ok(c) = serde_json::from_str::<Value>(&text) {
                    transcript.push(format!(
                        "GET /.well-known/agent-card.json -> {status}\n{text}"
                    ));
                    card = Some(c);
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        checks.check("agent card served", card.is_some(), "");
        let card = match card {
            Some(c) => c,
            None => {
                early_exit = true;
                break 'body;
            }
        };
        checks.check("card name", as_str(get(&card, "name")) == "Torogao", "");
        checks.check(
            "card provider is the studio",
            as_str(get(get(&card, "provider"), "organization")) == "Nice Thoughts Ranch",
            "",
        );
        checks.check(
            "card url",
            as_str(get(&card, "url")) == format!("{base}/"),
            "",
        );
        let skills: Vec<Value> = arr(get(&card, "skills")).to_vec();
        let skill_ids: Vec<&str> = skills.iter().map(|s| as_str(get(s, "id"))).collect();
        let mut si = skill_ids.clone();
        si.sort();
        let mut rn = reg_names.clone();
        rn.sort();
        checks.check(
            "card skills equal registry tools",
            si == rn,
            &format!("skills={si:?} registry={rn:?}"),
        );
        for spec in &reg_tools {
            let name = as_str(get(spec, "name"));
            let skill = skills
                .iter()
                .find(|s| as_str(get(s, "id")) == name)
                .cloned()
                .unwrap_or(Value::Null);
            checks.check(
                &format!("card skill[{name}]: description equals registry"),
                get(&skill, "description") == get(spec, "description"),
                "",
            );
        }

        let rpc =
            |transcript: &mut Vec<String>, method: &str, params: Value, id_: i64| -> (u32, Value) {
                let body = json!({"jsonrpc": "2.0", "id": id_, "method": method, "params": params});
                let (status, text) = http(
                    "POST",
                    &format!("{base}/"),
                    Some(pyjson::dumps_default(&body).as_bytes()),
                );
                transcript.push(format!("POST / {method} -> {status}\n{text}"));
                (status, serde_json::from_str(&text).unwrap_or(Value::Null))
            };

        // -- one full task round-trip: validate the rich fixture -----
        let send_task = |transcript: &mut Vec<String>,
                         tool: &str,
                         arguments: Value,
                         id_: i64|
         -> (u32, Value) {
            rpc(
                transcript,
                "message/send",
                json!({"message": {
                    "role": "user", "messageId": format!("m{id_}"),
                    "parts": [{"kind": "data", "data": {
                        "tool": tool, "arguments": arguments}}]}}),
                id_,
            )
        };

        let (_, resp) = send_task(&mut transcript, "validate", json!({"project": rich}), 1);
        let task = get(&resp, "result").clone();
        checks.check(
            "message/send validate: task completed",
            as_str(get(get(&task, "status"), "state")) == "completed",
            &pyjson::dumps_default(&resp)
                .chars()
                .take(200)
                .collect::<String>(),
        );
        let artifact = arr(get(&task, "artifacts"))
            .first()
            .cloned()
            .unwrap_or(Value::Null);
        let payload = get(
            arr(get(&artifact, "parts")).first().unwrap_or(&Value::Null),
            "data",
        )
        .clone();
        checks.check(
            "task artifact: validate payload clean",
            as_str(get(&payload, "result")) == "clean",
            "",
        );
        let task_id = get(&task, "id").clone();

        let (_, resp) = rpc(&mut transcript, "tasks/get", json!({"id": task_id}), 2);
        checks.check(
            "tasks/get: same task, same state",
            get(get(&resp, "result"), "id") == &task_id
                && as_str(get(get(get(&resp, "result"), "status"), "state")) == "completed",
            "",
        );

        // -- cancel of a terminal task returns it unchanged ----------
        let (_, resp) = rpc(&mut transcript, "tasks/cancel", json!({"id": task_id}), 3);
        checks.check(
            "tasks/cancel terminal: state stays completed",
            as_str(get(get(get(&resp, "result"), "status"), "state")) == "completed",
            "",
        );

        // -- failing task: missing project ---------------------------
        let (_, resp) = send_task(
            &mut transcript,
            "validate",
            json!({"project": "/nonexistent/x.inx"}),
            4,
        );
        let task = get(&resp, "result").clone();
        let payload = get(
            arr(get(
                arr(get(&task, "artifacts")).first().unwrap_or(&Value::Null),
                "parts",
            ))
            .first()
            .unwrap_or(&Value::Null),
            "data",
        )
        .clone();
        checks.check(
            "message/send missing project: task failed w/ typed error",
            as_str(get(get(&task, "status"), "state")) == "failed"
                && as_str(get(get(&payload, "error"), "code")) == "project_not_found",
            "",
        );

        // -- unknown tool task -> failed task naming unknown_tool ----
        let (_, resp) = send_task(&mut transcript, "no-such-tool", json!({}), 5);
        let task = get(&resp, "result").clone();
        let payload = get(
            arr(get(
                arr(get(&task, "artifacts")).first().unwrap_or(&Value::Null),
                "parts",
            ))
            .first()
            .unwrap_or(&Value::Null),
            "data",
        )
        .clone();
        checks.check(
            "message/send unknown tool: failed w/ unknown_tool",
            as_str(get(get(&task, "status"), "state")) == "failed"
                && as_str(get(get(&payload, "error"), "code")) == "unknown_tool",
            "",
        );

        // -- unknown task ----------------------------------------------
        let (_, resp) = rpc(&mut transcript, "tasks/get", json!({"id": "task-9999"}), 6);
        checks.check(
            "tasks/get unknown: task_not_found",
            as_str(get(get(get(&resp, "error"), "data"), "code")) == "task_not_found",
            "",
        );

        // -- bad JSON body ------------------------------------------------
        let (status, text) = http("POST", &format!("{base}/"), Some(b"{not json"));
        transcript.push(format!("POST / (bad json) -> {status}\n{text}"));
        let parsed: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        checks.check(
            "bad json: 400 parse_error",
            status == 400
                && as_str(get(get(get(&parsed, "error"), "data"), "code")) == "parse_error",
            "",
        );

        // -- unknown route --------------------------------------------
        let (status, _) = http("GET", &format!("{base}/nope"), None);
        checks.check("unknown route: 404", status == 404, "");

        std::fs::create_dir_all(work).expect("work dir");
        // Python writes the card with json.dump(card, f, indent=2).
        std::fs::write(
            format!("{work}/agent-card.json"),
            dumps_indent2(&card) + "\n",
        )
        .expect("write agent card");
    }

    // finally: terminate the server, keep its log in the transcript.
    let _ = proc.kill();
    let _ = proc.wait();
    let out = drain.join().unwrap_or_default();
    transcript.push(format!("server log:\n{out}"));
    std::fs::create_dir_all(work).expect("work dir");
    std::fs::write(
        format!("{work}/a2a-transcript.txt"),
        transcript.join("\n\n") + "\n",
    )
    .expect("write transcript");

    if early_exit {
        return std::process::ExitCode::from(1);
    }
    println!();
    if !checks.failures.is_empty() {
        println!("A2A HARNESS: FAIL ({} checks)", checks.failures.len());
        return std::process::ExitCode::from(1);
    }
    println!("A2A HARNESS: PASS");
    std::process::ExitCode::SUCCESS
}

/// Python `json.dump(card, f, indent=2)`: two-space indent,
/// `": "` after keys. Only used for the agent-card sidecar,
/// which is not a gate verdict.
fn dumps_indent2(v: &Value) -> String {
    fn w(out: &mut String, v: &Value, depth: usize) {
        match v {
            Value::Array(items) if !items.is_empty() => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push('\n');
                    out.push_str(&"  ".repeat(depth + 1));
                    w(out, item, depth + 1);
                }
                out.push('\n');
                out.push_str(&"  ".repeat(depth));
                out.push(']');
            }
            Value::Object(map) if !map.is_empty() => {
                out.push('{');
                for (i, (k, val)) in map.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push('\n');
                    out.push_str(&"  ".repeat(depth + 1));
                    out.push_str(&pyjson::dumps_default(&Value::String(k.clone())));
                    out.push_str(": ");
                    w(out, val, depth + 1);
                }
                out.push('\n');
                out.push_str(&"  ".repeat(depth));
                out.push('}');
            }
            other => out.push_str(&pyjson::dumps_default(other)),
        }
    }
    let mut s = String::new();
    w(&mut s, v, 0);
    s
}
