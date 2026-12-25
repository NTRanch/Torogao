//! The surface-parity battery (DESIGN §3.2): the same
//! scripted task through the headless, TUI, and GUI
//! faces produces byte-identical output, and the
//! capability census an agent can enumerate is
//! identical on every face.

use std::process::Command;

use torogao_phase1::core::{CAPABILITIES, CommandStack};
use torogao_phase1::script::run_script;

const CEL: &str = include_str!("fixtures/spec-cel.json");
const BLEND: &str = include_str!("fixtures/blend-multi.json");
const IK: &str = include_str!("fixtures/ik-two-bone.json");

fn scripted_task() -> String {
    format!("capabilities\nspec.validate {CEL}\nblend.compile {BLEND}\nik.solve {IK}\noplog\n")
}

fn core_output(script: &str) -> String {
    let mut stack = CommandStack::new();
    let mut out = String::new();
    for line in run_script(&mut stack, script) {
        out.push_str(&line.expect("scripted task must succeed"));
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
        "torogao-phase1-parity-{tag}-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("task.script");
    std::fs::write(&path, scripted_task()).expect("write script");
    path
}

#[test]
fn scripted_task_is_byte_identical_across_faces() {
    let script = scripted_task();
    let expected = core_output(&script);
    // The task really exercised the stack: census line,
    // three digests, and the op-log line.
    let lines: Vec<&str> = expected.lines().collect();
    assert_eq!(lines.len(), 5);
    assert_eq!(lines[0], CAPABILITIES.join(","));
    assert!(lines[4].contains("spec.validate"));

    let path = script_path("task");
    let path = path.to_str().expect("utf-8 path");

    let headless = run_bin(
        env!("CARGO_BIN_EXE_torogao-phase1-cli"),
        &["run-script", path],
    );
    let tui = run_bin(
        env!("CARGO_BIN_EXE_torogao-phase1-tui"),
        &["--scripted", path],
    );
    let gui = run_bin(
        env!("CARGO_BIN_EXE_torogao-phase1-gui"),
        &["--scripted", path],
    );
    assert_eq!(headless, expected);
    assert_eq!(tui, expected);
    assert_eq!(gui, expected);
}

#[test]
fn capability_census_is_identical_on_every_face() {
    let census = format!("{}\n", CAPABILITIES.join(","));

    let headless = run_bin(env!("CARGO_BIN_EXE_torogao-phase1-cli"), &["capabilities"]);
    assert_eq!(headless, census);

    let gui = run_bin(env!("CARGO_BIN_EXE_torogao-phase1-gui"), &[]);
    assert_eq!(gui, census);

    // The TUI answers the same census through the
    // scripted language.
    let dir = std::env::temp_dir().join(format!(
        "torogao-phase1-parity-census-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("census.script");
    std::fs::write(&path, "capabilities\n").expect("write script");
    let tui = run_bin(
        env!("CARGO_BIN_EXE_torogao-phase1-tui"),
        &["--scripted", path.to_str().expect("utf-8 path")],
    );
    assert_eq!(tui, census);
}
