//! The Phase 2 authoring battery (DESIGN §6 Phase 2
//! gate): four fixed authoring tasks — build a rig
//! variant, repaint a shoulder's weights, author a
//! corrective for a named pose, retime a blend — each
//! executed through the code face, the CLI, the TUI,
//! the GUI, and the MCP face, with artefact equivalence
//! per §3.2 (byte-identical outputs, hence byte-
//! identical artefacts, per face) and time/error
//! recorded per face (durations are printed for the
//! landing evidence; errors fail the battery).

use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Instant;

use torogao_phase2::core::{CAPABILITIES, EditorStack};
use torogao_phase2::script::run_script;

const BLEND: &str = r#"{"clips":[{"channels":{"arm.l":[{"t_us":0,"v_milli":100},{"t_us":100000,"v_milli":300}],"root.x":[{"t_us":0,"v_milli":0},{"t_us":100000,"v_milli":1000}]},"name":"walk"},{"channels":{"arm.l":[{"t_us":0,"v_milli":0},{"t_us":50000,"v_milli":500}]},"name":"wave"}],"duration_us":200000,"format":"torogao-blend-spec/1","ik":[],"tracks":[{"clip":"walk","mode":"normal","start_us":0,"transition":null,"weight":[{"t_us":0,"v_milli":1000}]},{"clip":"wave","mode":"additive","start_us":50000,"transition":{"curve":[{"t_us":0,"v_milli":0},{"t_us":50000,"v_milli":1000}],"window_us":50000},"weight":[{"t_us":0,"v_milli":800}]}]}"#;

fn base_doc() -> String {
    let doc = serde_json::json!({
        "format": "torogao-editor-doc/1",
        "name": "battery-base",
        "bones": [
            {"name": "root", "parent": null, "len_milli": 1000},
            {"name": "spine", "parent": "root", "len_milli": 500},
            {"name": "shoulder.l", "parent": "spine", "len_milli": 300},
            {"name": "arm.l", "parent": "shoulder.l", "len_milli": 300}
        ],
        "vertices": [
            {"name": "v-shoulder-1", "region": "shoulder", "pos_milli": [0, 10, 0],
             "weights": {"shoulder.l": 400, "spine": 600}},
            {"name": "v-shoulder-2", "region": "shoulder", "pos_milli": [5, 12, 0],
             "weights": {"shoulder.l": 300, "spine": 700}},
            {"name": "v-hand-1", "region": "hand", "pos_milli": [40, 10, 0],
             "weights": {"arm.l": 1000}},
            {"name": "v-torso-1", "region": "torso", "pos_milli": [0, 0, 0],
             "weights": {"spine": 1000}}
        ],
        "correctives": [],
        "ik": [],
        "blend": serde_json::from_str::<serde_json::Value>(BLEND).unwrap()
    });
    let value = serde_json::to_value(doc).unwrap();
    // Canonical form via the crate's own artefact path:
    // parse it as a document and re-export is overkill;
    // serde_json::to_string of the BTree-ordered value
    // is accepted by the parser on every face.
    serde_json::to_string(&value).unwrap()
}

fn tasks() -> Vec<(&'static str, String)> {
    let base = base_doc();
    vec![
        (
            "build-a-rig-variant",
            format!(
                "doc.new {base}\nrig.variant {{\"suffix\":\"-reach\",\"add_bone\":{{\"name\":\"spine.tip\",\"parent\":\"spine\",\"len_milli\":120}},\"scale_bone\":{{\"name\":\"spine\",\"len_milli\":550}}}}\ndoc.export\n"
            ),
        ),
        (
            "repaint-a-shoulders-weights",
            format!(
                "doc.new {base}\nweights.paint {{\"bone\":\"shoulder.l\",\"region\":\"shoulder\",\"weight_milli\":750}}\ndoc.export\n"
            ),
        ),
        (
            "author-a-corrective-for-a-named-pose",
            format!(
                "doc.new {base}\ncorrective.author {{\"name\":\"shoulder-lift\",\"pose\":\"reach-up\",\"channel\":\"shoulder.l\",\"delta_milli\":120}}\ndoc.export\n"
            ),
        ),
        (
            "retime-a-blend",
            format!("doc.new {base}\nblend.retime {{\"factor_milli\":1500}}\ndoc.export\n"),
        ),
    ]
}

fn core_output(script: &str) -> String {
    let mut stack = EditorStack::new();
    let mut out = String::new();
    for line in run_script(&mut stack, script) {
        out.push_str(&line.expect("battery task must succeed on the code face"));
        out.push('\n');
    }
    out
}

fn run_bin(bin: &str, args: &[&str]) -> String {
    let output = Command::new(bin)
        .args(args)
        .output()
        .expect("face binary runs");
    assert!(
        output.status.success(),
        "{bin} {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("stdout is utf-8")
}

fn script_path(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "torogao-phase2-battery-{tag}-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.join("task.script")
}

/// Drive one task through the MCP face: one tools/call
/// per script line, collecting the tool result texts.
fn mcp_output(script: &str) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_torogao-phase2-mcp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("mcp face spawns");
    let mut requests = String::new();
    requests.push_str("{\"jsonrpc\":\"2.0\",\"id\":0,\"method\":\"initialize\",\"params\":{}}\n");
    let mut id = 0_i64;
    for line in script.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        id += 1;
        let (head, payload) = match line.split_once(char::is_whitespace) {
            Some((h, p)) => (h, p.trim()),
            None => (line, ""),
        };
        let request = serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {
                "name": head,
                "arguments": if payload.is_empty() {
                    serde_json::json!({})
                } else {
                    serde_json::json!({"payload": payload})
                }
            }
        });
        requests.push_str(&request.to_string());
        requests.push('\n');
    }
    {
        let stdin = child.stdin.as_mut().expect("mcp stdin");
        stdin
            .write_all(requests.as_bytes())
            .expect("write requests");
    }
    let output = child.wait_with_output().expect("mcp face exits");
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("utf-8");
    let mut by_id: Vec<(i64, String)> = Vec::new();
    for line in stdout.lines() {
        let value: serde_json::Value = serde_json::from_str(line).expect("json-rpc line");
        let rid = value
            .get("id")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(-1);
        if rid == 0 {
            continue;
        }
        let text = value
            .pointer("/result/content/0/text")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string();
        let is_error = value
            .pointer("/result/isError")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        assert!(!is_error, "mcp tool call failed: {text}");
        by_id.push((rid, text));
    }
    by_id.sort();
    let mut out = String::new();
    for (_, text) in by_id {
        out.push_str(&text);
        out.push('\n');
    }
    out
}

#[test]
fn four_task_battery_is_byte_identical_through_all_faces() {
    for (name, script) in tasks() {
        let path = script_path(name);
        std::fs::write(&path, &script).expect("write script");
        let path = path.to_str().expect("utf-8 path");

        let start = Instant::now();
        let expected = core_output(&script);
        let t_code = start.elapsed();

        let start = Instant::now();
        let cli = run_bin(
            env!("CARGO_BIN_EXE_torogao-phase2-cli"),
            &["run-script", path],
        );
        let t_cli = start.elapsed();

        let start = Instant::now();
        let tui = run_bin(
            env!("CARGO_BIN_EXE_torogao-phase2-tui"),
            &["--scripted", path],
        );
        let t_tui = start.elapsed();

        let start = Instant::now();
        let gui = run_bin(
            env!("CARGO_BIN_EXE_torogao-phase2-gui"),
            &["--scripted", path],
        );
        let t_gui = start.elapsed();

        let start = Instant::now();
        let mcp = mcp_output(&script);
        let t_mcp = start.elapsed();

        eprintln!(
            "battery {name}: code={}us cli={}us tui={}us gui={}us mcp={}us errors=0",
            t_code.as_micros(),
            t_cli.as_micros(),
            t_tui.as_micros(),
            t_gui.as_micros(),
            t_mcp.as_micros()
        );
        assert_eq!(cli, expected, "CLI face diverges on {name}");
        assert_eq!(tui, expected, "TUI face diverges on {name}");
        assert_eq!(gui, expected, "GUI face diverges on {name}");
        assert_eq!(mcp, expected, "MCP face diverges on {name}");
        // The task really exercised the stack: doc.new,
        // the task command, and the export digest line.
        let lines: Vec<&str> = expected.lines().collect();
        assert_eq!(lines.len(), 3, "task {name} output: {expected}");
        assert!(lines[2].starts_with("doc.export "));
    }
}

#[test]
fn capability_census_is_identical_on_every_face() {
    let census = format!("{}\n", CAPABILITIES.join(","));
    let cli = run_bin(env!("CARGO_BIN_EXE_torogao-phase2-cli"), &["capabilities"]);
    assert_eq!(cli, census);
    let gui = run_bin(env!("CARGO_BIN_EXE_torogao-phase2-gui"), &[]);
    assert_eq!(gui, census);

    // The MCP tool census must match the command census.
    let mut child = Command::new(env!("CARGO_BIN_EXE_torogao-phase2-mcp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("mcp face spawns");
    {
        let stdin = child.stdin.as_mut().expect("mcp stdin");
        stdin
            .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\",\"params\":{}}\n")
            .expect("write tools/list");
    }
    let output = child.wait_with_output().expect("mcp face exits");
    let stdout = String::from_utf8(output.stdout).expect("utf-8");
    let value: serde_json::Value =
        serde_json::from_str(stdout.lines().next().expect("one response")).expect("json");
    let tools = value
        .pointer("/result/tools")
        .and_then(serde_json::Value::as_array)
        .expect("tools array");
    let names: Vec<&str> = tools
        .iter()
        .map(|t| {
            t.get("name")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
        })
        .collect();
    assert_eq!(names, CAPABILITIES.to_vec(), "MCP census != command census");
}
