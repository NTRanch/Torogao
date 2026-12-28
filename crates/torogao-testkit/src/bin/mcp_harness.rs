//! MCP harness for `torogao-cli mcp` (Torogao P1.5 gate).
//! Rust port of `tests/harness/p15/mcp_harness.py`.
//!
//! Drives the server as a stdio child and exercises:
//! initialize, tools/list (diffed against `registry-dump`),
//! one call per registered tool against the rich fixture,
//! disabled-tool call, unknown tool, malformed frame,
//! oversized frame, blank lines, and clean EOF shutdown.
//!
//! Usage: mcp-harness <torogao-cli-binary> <fixtures-dir> <work-dir>
//! Exit code 0 = all checks pass.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use torogao_testkit::{arr, as_str, get, pyjson, run_cmd};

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
    let rich = format!("{fixtures}/rich.inx");
    let export_dir = format!("{work}/mcp-export");
    let mut checks = Checks {
        failures: Vec::new(),
    };

    // The registry of record, straight from the binary.
    let dump = run_cmd(binary, &["registry-dump".to_string()], &[], 60);
    let registry: Value = serde_json::from_str(&dump.stdout).expect("registry-dump json");
    let reg_tools: Vec<Value> = arr(get(&registry, "tools")).to_vec();

    let mut proc = Command::new(binary)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn mcp server");
    let mut stdin = proc.stdin.take().expect("stdin");
    let mut stdout = BufReader::new(proc.stdout.take().expect("stdout"));
    let mut transcript: Vec<String> = Vec::new();

    macro_rules! send {
        ($line:expr) => {{
            let line: String = $line;
            transcript.push(format!(">>> {line}"));
            stdin.write_all(line.as_bytes()).expect("write frame");
            stdin.write_all(b"\n").expect("write newline");
            stdin.flush().expect("flush");
        }};
    }
    macro_rules! recv {
        () => {{
            let mut line = String::new();
            let n = stdout.read_line(&mut line).expect("read frame");
            if n == 0 {
                panic!("server closed stdout unexpectedly");
            }
            transcript.push(format!("<<< {}", line.trim_end()));
            serde_json::from_str::<Value>(line.trim_end()).expect("response json")
        }};
    }

    // -- initialize --------------------------------------------------
    send!(pyjson::dumps_default(
        &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2024-11-05", "capabilities": {},
        "clientInfo": {"name": "p15-harness", "version": "1.0"}}})
    ));
    let resp: Value = recv!();
    checks.check(
        "initialize: result",
        get(&resp, "id") == &json!(1) && resp.get("result").is_some(),
        "",
    );
    // The Python harness indexed resp["result"]["protocolVersion"]
    // next and died with KeyError (exit 1) when initialize failed;
    // mirror that stop exactly rather than cascading failures.
    if resp.get("result").is_none() {
        return std::process::ExitCode::from(1);
    }
    checks.check(
        "initialize: protocolVersion",
        as_str(get(get(&resp, "result"), "protocolVersion")) == "2024-11-05",
        "",
    );
    checks.check(
        "initialize: serverInfo name",
        as_str(get(get(get(&resp, "result"), "serverInfo"), "name")) == "torogao",
        "",
    );
    send!(pyjson::dumps_default(
        &json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
    ));

    // -- tools/list must equal the registry exactly ------------------
    send!(pyjson::dumps_default(
        &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})
    ));
    let resp: Value = recv!();
    let listed: Vec<Value> = arr(get(get(&resp, "result"), "tools")).to_vec();
    let listed_names: Vec<&str> = listed.iter().map(|t| as_str(get(t, "name"))).collect();
    let reg_names: Vec<&str> = reg_tools.iter().map(|t| as_str(get(t, "name"))).collect();
    let mut ln = listed_names.clone();
    ln.sort();
    let mut rn = reg_names.clone();
    rn.sort();
    checks.check(
        "tools/list: names equal registry",
        ln == rn,
        &format!("listed={ln:?} registry={rn:?}"),
    );
    for spec in &reg_tools {
        let name = as_str(get(spec, "name"));
        let t = listed
            .iter()
            .find(|t| as_str(get(t, "name")) == name)
            .cloned()
            .unwrap_or(Value::Null);
        checks.check(
            &format!("tools/list[{name}]: description equals registry"),
            get(&t, "description") == get(spec, "description"),
            "",
        );
        checks.check(
            &format!("tools/list[{name}]: inputSchema equals registry"),
            get(&t, "inputSchema") == get(spec, "inputSchema"),
            "",
        );
        checks.check(
            &format!("tools/list[{name}]: posture annotation"),
            get(get(&t, "annotations"), "torogao:posture") == get(spec, "posture"),
            "",
        );
    }

    // -- one call per enabled tool, against the rich fixture ---------
    let calls: Vec<(&str, Value)> = vec![
        ("inspect", json!({"project": rich})),
        ("validate", json!({"project": rich})),
        ("project-info", json!({"project": rich})),
        ("export-rig", json!({"project": rich, "out": export_dir})),
    ];
    let mut next_id = 10;
    let mut results: Vec<(String, Value)> = Vec::new();
    for (name, call_args) in &calls {
        next_id += 1;
        send!(pyjson::dumps_default(
            &json!({"jsonrpc": "2.0", "id": next_id, "method": "tools/call",
              "params": {"name": name, "arguments": call_args}})
        ));
        let resp: Value = recv!();
        let res = get(&resp, "result").clone();
        checks.check(
            &format!("call {name}: not an error"),
            get(&res, "isError") == &json!(false),
            &pyjson::dumps_default(&resp)
                .chars()
                .take(200)
                .collect::<String>(),
        );
        results.push((name.to_string(), get(&res, "structuredContent").clone()));
    }
    let result_of = |name: &str| -> Value {
        results
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
            .unwrap_or(Value::Null)
    };
    checks.check(
        "call validate: rich fixture is clean",
        as_str(get(&result_of("validate"), "result")) == "clean",
        "",
    );
    checks.check(
        "call inspect: census meta name",
        as_str(get(
            get(get(&result_of("inspect"), "census"), "meta"),
            "name",
        )) == "Rich Fixture",
        "",
    );
    checks.check(
        "call project-info: container INP + payload",
        as_str(get(&result_of("project-info"), "container")) == "INP"
            && get(&result_of("project-info"), "payload") == &json!(true),
        "",
    );
    checks.check(
        "call export-rig: model file written",
        std::path::Path::new(&format!("{export_dir}/rich.model.json")).is_file(),
        "",
    );

    // -- execution-level error is a tool result, not a crash ---------
    next_id += 1;
    send!(pyjson::dumps_default(
        &json!({"jsonrpc": "2.0", "id": next_id, "method": "tools/call",
          "params": {"name": "validate",
                     "arguments": {"project": "/nonexistent/x.inx"}}})
    ));
    let resp: Value = recv!();
    checks.check(
        "call validate missing project: isError result",
        get(get(&resp, "result"), "isError") == &json!(true)
            && as_str(get(&get(&resp, "result")["content"][0], "text"))
                .contains("project_not_found"),
        "",
    );

    // -- disabled tool -> typed protocol error naming the gate -------
    next_id += 1;
    send!(pyjson::dumps_default(
        &json!({"jsonrpc": "2.0", "id": next_id, "method": "tools/call",
          "params": {"name": "apply-fixes", "arguments": {"project": rich}}})
    ));
    let resp: Value = recv!();
    let err = get(&resp, "error").clone();
    checks.check(
        "call apply-fixes: tool_disabled with gate",
        (as_str(get(get(&err, "data"), "code")) == "tool_disabled"
            && as_str(get(get(&err, "data"), "message")).contains("mutation gate"))
            || as_str(get(&err, "message")).contains("mutation gate"),
        "",
    );

    // -- unknown tool -------------------------------------------------
    next_id += 1;
    send!(pyjson::dumps_default(
        &json!({"jsonrpc": "2.0", "id": next_id, "method": "tools/call",
          "params": {"name": "no-such-tool", "arguments": {}}})
    ));
    let resp: Value = recv!();
    checks.check(
        "call unknown tool: unknown_tool error",
        as_str(get(get(get(&resp, "error"), "data"), "code")) == "unknown_tool",
        "",
    );

    // -- malformed frame ----------------------------------------------
    send!("{not json".to_string());
    let resp: Value = recv!();
    checks.check(
        "malformed frame: parse_error, id null",
        as_str(get(get(get(&resp, "error"), "data"), "code")) == "parse_error"
            && get(&resp, "id") == &Value::Null,
        "",
    );

    // -- unknown method ------------------------------------------------
    next_id += 1;
    send!(pyjson::dumps_default(
        &json!({"jsonrpc": "2.0", "id": next_id, "method": "bogus/method"})
    ));
    let resp: Value = recv!();
    checks.check(
        "unknown method: method_not_found",
        as_str(get(get(get(&resp, "error"), "data"), "code")) == "method_not_found",
        "",
    );

    // -- blank line is ignored (next response is the ping's) ----------
    stdin.write_all(b"\n").expect("blank line");
    stdin.flush().expect("flush blank");
    transcript.push(">>> (blank line)".to_string());
    next_id += 1;
    send!(pyjson::dumps_default(
        &json!({"jsonrpc": "2.0", "id": next_id, "method": "ping"})
    ));
    let resp: Value = recv!();
    checks.check(
        "blank line ignored, ping answered",
        get(&resp, "id") == &json!(next_id) && resp.get("result").is_some(),
        "",
    );

    // -- oversized frame: typed error, then stream still in sync ------
    let big = format!(
        "{{\"jsonrpc\": \"2.0\", \"id\": 777, \"method\": \"ping\", \"padding\": \"{}\"}}",
        "x".repeat(2 * 1024 * 1024)
    );
    send!(big);
    let resp: Value = recv!();
    checks.check(
        "oversized frame: frame_too_large",
        as_str(get(get(get(&resp, "error"), "data"), "code")) == "frame_too_large",
        "",
    );
    next_id += 1;
    send!(pyjson::dumps_default(
        &json!({"jsonrpc": "2.0", "id": next_id, "method": "ping"})
    ));
    let resp: Value = recv!();
    checks.check(
        "stream in sync after oversized frame",
        get(&resp, "id") == &json!(next_id) && resp.get("result").is_some(),
        "",
    );

    // -- EOF: clean exit -----------------------------------------------
    drop(stdin);
    let status = proc.wait().expect("wait for server exit");
    let rc = status.code().unwrap_or(-1);
    checks.check("EOF: server exits 0", rc == 0, &format!("rc={rc}"));

    std::fs::create_dir_all(work).expect("work dir");
    std::fs::write(
        format!("{work}/mcp-transcript.txt"),
        transcript.join("\n") + "\n",
    )
    .expect("write transcript");

    println!();
    if !checks.failures.is_empty() {
        println!("MCP HARNESS: FAIL ({} checks)", checks.failures.len());
        return std::process::ExitCode::from(1);
    }
    println!("MCP HARNESS: PASS");
    std::process::ExitCode::SUCCESS
}
