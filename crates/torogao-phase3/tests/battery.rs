//! The surface-parity battery (DESIGN §3.2, SPEC §8(d)
//! at Step 1 scope): one scripted sculpt task executed
//! through the code face, the CLI, the TUI, the GUI and
//! the MCP face produces byte-identical outcome lines
//! on every face; the MCP tool census equals the
//! command census; and op-log continuity holds across
//! real processes (process 1 writes, process 2 resumes
//! and undoes, process 3 redoes).

use std::io::Write;
use std::process::{Command as Proc, Stdio};

use torogao_phase3::bench::sphere_doc;
use torogao_phase3::core::{CAPABILITIES, Command, MeshStack};
use torogao_phase3::script::run_script;
use torogao_phase3::stroke::{Falloff, Sample, Stroke, Symmetry, Tool};

fn task_script() -> String {
    let doc = sphere_doc(300, "battery");
    let doc_json = serde_json::to_string(&doc).unwrap();
    let mk = |tool: Tool, pos: [f32; 3], target: f32| {
        let s = Stroke {
            tool,
            samples: vec![
                Sample {
                    pos,
                    radius: 0.9,
                    strength: 0.5,
                },
                Sample {
                    pos: [pos[0] + 0.1, pos[1], pos[2]],
                    radius: 0.9,
                    strength: 0.5,
                },
            ],
            radius_curve: Vec::new(),
            strength_curve: Vec::new(),
            falloff: Falloff::Smooth,
            seed: 9,
            symmetry: Symmetry::None,
            level: 0,
            direction: 1,
            mask_target: target,
        };
        format!("{} {}", tool.command_name(), serde_json::to_string(&s).unwrap())
    };
    let mk_level = |tool: Tool, pos: [f32; 3], level: u8| {
        let mut s = Stroke {
            tool,
            samples: vec![Sample {
                pos,
                radius: 0.9,
                strength: 0.5,
            }],
            radius_curve: Vec::new(),
            strength_curve: Vec::new(),
            falloff: Falloff::Smooth,
            seed: 11,
            symmetry: Symmetry::None,
            level,
            direction: 1,
            mask_target: 1.0,
        };
        s.samples.push(Sample {
            pos: [pos[0] + 0.1, pos[1], pos[2]],
            radius: 0.9,
            strength: 0.5,
        });
        format!("{} {}", tool.command_name(), serde_json::to_string(&s).unwrap())
    };
    // Step 3: repair, a retopo session on the small
    // patch (explicit commit budgets — an 8x5 patch is
    // pole-dominated, quad ratio 0.60), and the UV
    // chain on the committed patch (34 verts; poles 0
    // and 33; ring(j, i) = 1 + (j-1)*8 + i).
    let ring = |j: u32, i: u32| 1 + (j - 1) * 8 + (i % 8);
    let mut seam_edges: Vec<[u32; 2]> = Vec::new();
    for col in [0u32, 4] {
        seam_edges.push([0, ring(1, col)]);
        for j in 1..4 {
            seam_edges.push([ring(j, col), ring(j + 1, col)]);
        }
        seam_edges.push([ring(4, col), 33]);
    }
    for i in 0..8 {
        seam_edges.push([ring(2, i), ring(2, i + 1)]);
    }
    let seam_json = serde_json::to_string(&seam_edges).unwrap();
    [
        "capabilities".to_string(),
        format!("mesh.new {doc_json}"),
        mk(Tool::Mask, [0.0, 1.0, 0.0], 1.0),
        mk(Tool::Draw, [0.0, 1.0, 0.0], 1.0),
        mk(Tool::Smooth, [0.5, 0.5, 0.5], 1.0),
        mk(Tool::Grab, [0.0, 0.0, 1.0], 1.0),
        // Step 2: build level 1, stroke there, switch back.
        "mesh.sculpt.set_level {\"level\":1}".to_string(),
        mk_level(Tool::Draw, [0.0, 1.0, 0.0], 1),
        "mesh.sculpt.set_level {\"level\":0}".to_string(),
        // Step 3 lines (see above).
        "mesh.repair.merge_duplicates {}".to_string(),
        "mesh.retopo.begin {\"source_level\":0}".to_string(),
        "mesh.retopo.quad_patch {\"cols\":8,\"rows\":5}".to_string(),
        "mesh.retopo.project {}".to_string(),
        "mesh.retopo.relax {\"iterations\":1,\"strength\":1.0}".to_string(),
        "mesh.retopo.commit {\"max_verts\":8000,\"min_quad_ratio\":0.5}".to_string(),
        format!("mesh.uv.seam_mark {{\"edges\":{seam_json}}}"),
        "mesh.uv.unwrap {}".to_string(),
        "mesh.uv.pack {}".to_string(),
        "mesh.uv.repair {\"fixes\":[]}".to_string(),
        "mesh.undo".to_string(),
        "mesh.redo".to_string(),
        "mesh.export".to_string(),
        "mesh.viewport.describe".to_string(),
        "oplog".to_string(),
    ]
    .join("\n")
}

fn run_bin(bin: &str, args: &[&str], stdin_text: Option<&str>) -> String {
    let mut child = Proc::new(bin)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {bin}: {e}"));
    if let Some(text) = stdin_text {
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{bin} failed");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn battery_byte_identical_across_all_faces() {
    let script = task_script();

    // Code face.
    let mut stack = MeshStack::new();
    let code_lines: Vec<String> = run_script(&mut stack, &script)
        .into_iter()
        .map(|r| r.unwrap())
        .collect();

    let dir = std::env::temp_dir().join(format!("torogao-phase3-battery-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let script_path = dir.join("task.txt");
    std::fs::write(&script_path, &script).unwrap();
    let script_arg = script_path.to_str().unwrap().to_string();

    let cli = run_bin(
        env!("CARGO_BIN_EXE_torogao-phase3-cli"),
        &["run-script", &script_arg],
        None,
    );
    let tui = run_bin(
        env!("CARGO_BIN_EXE_torogao-phase3-tui"),
        &["--scripted", &script_arg],
        None,
    );
    let gui = run_bin(
        env!("CARGO_BIN_EXE_torogao-phase3-gui"),
        &["--scripted", &script_arg],
        None,
    );

    let expected = code_lines.join("\n") + "\n";
    assert_eq!(cli, expected, "CLI face diverged");
    assert_eq!(tui, expected, "TUI face diverged");
    assert_eq!(gui, expected, "GUI face diverged");

    // The census line is the first line on every face.
    assert_eq!(code_lines[0], CAPABILITIES.join(","));
}

#[test]
fn mcp_census_equals_command_census_and_calls_match() {
    let script = task_script();
    let mut stack = MeshStack::new();
    let code_lines: Vec<String> = run_script(&mut stack, &script)
        .into_iter()
        .map(|r| r.unwrap())
        .collect();

    // Drive the MCP face as a real process: list tools,
    // then call every scripted command in order.
    let mut requests = String::new();
    requests.push_str("{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\n");
    let mut id = 2;
    let mut expected_texts: Vec<String> = Vec::new();
    for (line_idx, line) in script.lines().enumerate() {
        if line_idx == 0 {
            continue; // the capabilities line is the census itself
        }
        if line == "oplog" {
            continue; // op-log text is a script-language verb, not a tool
        }
        let (head, payload) = match line.split_once(char::is_whitespace) {
            Some((h, p)) => (h, p.trim().to_string()),
            None => (line, String::new()),
        };
        let args = if payload.is_empty() {
            serde_json::json!({})
        } else {
            serde_json::json!({"payload": payload})
        };
        requests.push_str(&format!(
            "{}\n",
            serde_json::json!({
                "jsonrpc": "2.0", "id": id, "method": "tools/call",
                "params": {"name": head, "arguments": args}
            })
        ));
        id += 1;
        expected_texts.push(code_lines[line_idx].clone());
    }
    let stdout = run_bin(
        env!("CARGO_BIN_EXE_torogao-phase3-mcp"),
        &[],
        Some(&requests),
    );
    let responses: Vec<serde_json::Value> = stdout
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let tools = responses[0]["result"]["tools"].as_array().unwrap();
    let tool_names: Vec<&str> = tools
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(tool_names, CAPABILITIES.to_vec(), "MCP census != command census");
    for (i, expected) in expected_texts.iter().enumerate() {
        let resp = &responses[i + 1];
        assert_eq!(resp["result"]["isError"], false, "MCP call {} errored", i);
        assert_eq!(
            resp["result"]["content"][0]["text"].as_str().unwrap(),
            expected,
            "MCP outcome {} diverged from the code face",
            i
        );
    }
}

#[test]
fn cross_process_oplog_continuity() {
    // Process 1 (CLI) runs the first half and writes
    // the op-log; process 2 resumes, undoes, and its
    // export must equal the pre-sculpt hash; process 3
    // resumes process 2's log and redoes.
    let dir = std::env::temp_dir().join(format!("torogao-phase3-continuity-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let oplog_path = dir.join("session.jsonl");
    let oplog_arg = oplog_path.to_str().unwrap().to_string();

    let doc = sphere_doc(300, "continuity");
    let doc_json = serde_json::to_string(&doc).unwrap();
    let draw = {
        let s = Stroke {
            tool: Tool::Draw,
            samples: vec![Sample {
                pos: [0.0, 1.0, 0.0],
                radius: 0.9,
                strength: 0.5,
            }],
            radius_curve: Vec::new(),
            strength_curve: Vec::new(),
            falloff: Falloff::Smooth,
            seed: 3,
            symmetry: Symmetry::None,
            level: 0,
            direction: 1,
            mask_target: 1.0,
        };
        format!("mesh.draw {}", serde_json::to_string(&s).unwrap())
    };

    let part1_path = dir.join("part1.txt");
    std::fs::write(&part1_path, format!("mesh.new {doc_json}\n{draw}\n")).unwrap();
    let out1 = run_bin(
        env!("CARGO_BIN_EXE_torogao-phase3-cli"),
        &["run-script", part1_path.to_str().unwrap(), "--oplog", &oplog_arg],
        None,
    );
    let sculpted_hash = out1.lines().last().unwrap().to_string();

    // The expected pre-sculpt hash, from the code face.
    let mut fresh = MeshStack::new();
    fresh.execute(&Command::MeshNew(doc)).unwrap();
    let base_line = format!("mesh.new {}", fresh.doc_hash());

    let part2_path = dir.join("part2.txt");
    std::fs::write(&part2_path, "mesh.undo\nmesh.export\n").unwrap();
    let out2 = run_bin(
        env!("CARGO_BIN_EXE_torogao-phase3-cli"),
        &["run-script", part2_path.to_str().unwrap(), "--oplog", &oplog_arg],
        None,
    );
    assert_eq!(
        out2.lines().last().unwrap(),
        format!("mesh.export {}", fresh.doc_hash()),
        "process 2's undo did not restore the base document"
    );
    assert!(base_line.starts_with("mesh.new "));

    let part3_path = dir.join("part3.txt");
    std::fs::write(&part3_path, "mesh.redo\nmesh.export\n").unwrap();
    let out3 = run_bin(
        env!("CARGO_BIN_EXE_torogao-phase3-cli"),
        &["run-script", part3_path.to_str().unwrap(), "--oplog", &oplog_arg],
        None,
    );
    assert_eq!(
        out3.lines().last().unwrap(),
        sculpted_hash.replace("mesh.draw", "mesh.export"),
        "process 3's redo did not reproduce the sculpt"
    );
}
