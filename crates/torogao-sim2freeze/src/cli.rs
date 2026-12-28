//! The sim2freeze CLI: orchestration stages (build/bake via
//! the Blender-side scene script), freeze/validate/eval gates
//! and the twin + control report — the Python `main`/`cmd_run`
//! surface, unchanged.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Map, Value};

use crate::pyjson;
use crate::{BAND, COMPILER, convert, frame_delta};

fn die(msg: &str) -> ! {
    eprintln!("{msg}");
    std::process::exit(1);
}

struct RunOut {
    stdout: String,
    stderr: String,
    code: i32,
}

fn run(cmd: &[String], extra_env: &[(String, String)]) -> RunOut {
    let mut c = Command::new(&cmd[0]);
    c.args(&cmd[1..]);
    for (k, v) in extra_env {
        c.env(k, v);
    }
    let Output {
        status,
        stdout,
        stderr,
    } = c
        .output()
        .unwrap_or_else(|e| die(&format!("cannot run {}: {e}", cmd[0])));
    RunOut {
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        code: status.code().unwrap_or(-1),
    }
}

fn tail_chars(s: &str, n: usize) -> String {
    let count = s.chars().count();
    s.chars().skip(count.saturating_sub(n)).collect()
}

fn blender(args: &[String], scene_py: &str, extra_env: &[(String, String)]) -> RunOut {
    let bl = std::env::var("BLENDER").unwrap_or_else(|_| {
        let home = std::env::var("HOME").unwrap_or_default();
        format!("{home}/.cache/azoth/blender-official/blender-5.3.0-linux-x64/blender")
    });
    let mut cmd = vec![
        bl,
        "-b".into(),
        "--factory-startup".into(),
        "--python".into(),
        scene_py.into(),
        "--".into(),
    ];
    cmd.extend(args.iter().cloned());
    let r = run(&cmd, extra_env);
    if r.code != 0 {
        let args_repr = args
            .iter()
            .map(|a| format!("'{a}'"))
            .collect::<Vec<_>>()
            .join(", ");
        die(&format!(
            "blender failed ([{args_repr}]):\n{}\n{}",
            tail_chars(&r.stdout, 2000),
            tail_chars(&r.stderr, 1000)
        ));
    }
    r
}

fn freeze(checker: &str, source_path: &Path, frozen_path: &Path) -> String {
    let r = run(
        &[
            checker.into(),
            "--freeze".into(),
            COMPILER.into(),
            BAND.into(),
            source_path.to_string_lossy().into_owned(),
        ],
        &[],
    );
    if r.code != 0 {
        die(&format!(
            "freeze refused {}: {}",
            source_path.display(),
            r.stderr.trim()
        ));
    }
    std::fs::write(frozen_path, &r.stdout).expect("write frozen");
    let doc: Value = serde_json::from_str(&r.stdout).expect("freeze output parses");
    doc.pointer("/freeze/sha256")
        .and_then(Value::as_str)
        .expect("freeze hash present")
        .to_string()
}

fn validate(checker: &str, path: &Path) -> (bool, String) {
    let r = run(&[checker.into(), path.to_string_lossy().into_owned()], &[]);
    (
        r.code == 0,
        format!("{}{}", r.stdout, r.stderr).trim().to_string(),
    )
}

fn eval_digest(evaluator: &str, path: &Path) -> String {
    let r = run(
        &[evaluator.into(), path.to_string_lossy().into_owned()],
        &[],
    );
    if r.code != 0 {
        die(&format!(
            "eval failed {}: {} {}",
            path.display(),
            r.stdout,
            r.stderr
        ));
    }
    r.stdout.trim().to_string()
}

pub struct Args {
    pub cls: String,
    pub workdir: PathBuf,
    pub runs: usize,
    pub perturb: bool,
    pub checker: String,
    pub evaluator: String,
    pub scene_py: String,
    pub rig: PathBuf,
}

fn stage_bake(args: &Args, cls: &str, tag: &str, perturb: bool) -> Map<String, Value> {
    let wd = &args.workdir;
    let outdir = wd.join("out").join(tag);
    std::fs::create_dir_all(&outdir).expect("create outdir");
    let mut env = vec![("SIM2FREEZE_TAG".to_string(), tag.to_string())];
    if perturb {
        env.push(("SIM2FREEZE_PERTURB".to_string(), "1".to_string()));
    }
    let wd_s = wd.to_string_lossy().into_owned();
    blender(
        &["build".into(), cls.into(), wd_s.clone()],
        &args.scene_py,
        &env,
    );
    blender(&["bake".into(), cls.into(), wd_s], &args.scene_py, &env);
    let src = wd.join("out").join(format!("{cls}-samples.json"));
    let dst = outdir.join(format!("{cls}-samples.json"));
    std::fs::rename(&src, &dst).expect("move samples");
    let conv = outdir.join(format!("{cls}.source.json"));
    convert(&dst, &args.rig, cls, &conv).expect("convert");
    let frozen = outdir.join(format!("{cls}.clip.json"));
    let h = freeze(&args.checker, &conv, &frozen);
    let (ok, msg) = validate(&args.checker, &frozen);
    let digest = eval_digest(&args.evaluator, &frozen);
    let mut m = Map::new();
    m.insert("tag".into(), Value::String(tag.into()));
    m.insert(
        "samples".into(),
        Value::String(dst.to_string_lossy().into_owned()),
    );
    m.insert(
        "source".into(),
        Value::String(conv.to_string_lossy().into_owned()),
    );
    m.insert(
        "frozen".into(),
        Value::String(frozen.to_string_lossy().into_owned()),
    );
    m.insert("freeze_sha256".into(), Value::String(h));
    m.insert("valid".into(), Value::Bool(ok));
    m.insert("validate_msg".into(), Value::String(msg));
    m.insert("eval".into(), Value::String(digest));
    m
}

fn cmd_run(args: &Args) -> i32 {
    let cls = &args.cls;
    let runs: Vec<Map<String, Value>> = (0..args.runs)
        .map(|i| stage_bake(args, cls, &format!("run{}", i + 1), false))
        .collect();
    let mut report = Map::new();
    report.insert("class".into(), Value::String(cls.clone()));
    report.insert(
        "runs".into(),
        Value::Array(runs.iter().cloned().map(Value::Object).collect()),
    );
    if args.runs >= 2 {
        let s0 = PathBuf::from(runs[0]["samples"].as_str().unwrap_or(""));
        let s1 = PathBuf::from(runs[1]["samples"].as_str().unwrap_or(""));
        let (worst, first) = frame_delta(&s0, &s1);
        let mut twin = Map::new();
        twin.insert(
            "samples_byte_identical".into(),
            Value::Bool(
                std::fs::read(&s0).unwrap_or_default() == std::fs::read(&s1).unwrap_or_default(),
            ),
        );
        twin.insert(
            "freeze_hash_equal".into(),
            Value::Bool(runs[0]["freeze_sha256"] == runs[1]["freeze_sha256"]),
        );
        twin.insert(
            "max_frame_delta".into(),
            serde_json::Number::from_f64(worst)
                .map(Value::Number)
                .unwrap_or(Value::Null),
        );
        twin.insert("first_divergent_frame".into(), first.unwrap_or(Value::Null));
        report.insert("twin".into(), Value::Object(twin));
    }
    if args.perturb {
        let p = stage_bake(args, cls, "perturb", true);
        let mut pc = Map::new();
        pc.insert("freeze_sha256".into(), p["freeze_sha256"].clone());
        pc.insert(
            "differs_from_run1".into(),
            Value::Bool(p["freeze_sha256"] != runs[0]["freeze_sha256"]),
        );
        report.insert("perturb_control".into(), Value::Object(pc));
    }
    // replay control: eval the frozen clip twice; digests must match and the
    // evaluator is a pure document reader (no Blender, no solver) by construction.
    let frozen0 = PathBuf::from(runs[0]["frozen"].as_str().unwrap_or(""));
    let d2 = eval_digest(&args.evaluator, &frozen0);
    let mut replay = Map::new();
    replay.insert(
        "eval_digest_stable".into(),
        Value::Bool(d2 == runs[0]["eval"].as_str().unwrap_or("")),
    );
    replay.insert("digest".into(), Value::String(d2));
    report.insert("replay_control".into(), Value::Object(replay));
    let report = Value::Object(report);
    let out = args.workdir.join("out").join(format!("{cls}-report.json"));
    std::fs::write(&out, pyjson::dumps_indent1(&report)).expect("write report");
    println!("{}", pyjson::dumps_indent1(&report));
    let twin_ok = report
        .pointer("/twin/freeze_hash_equal")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let pert_ok = report
        .pointer("/perturb_control/differs_from_run1")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let replay_ok = report
        .pointer("/replay_control/eval_digest_stable")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let all_valid = runs.iter().all(|r| r["valid"].as_bool().unwrap_or(false));
    if !(twin_ok && pert_ok && replay_ok && all_valid) {
        return 1;
    }
    0
}

const USAGE: &str = "usage: torogao-sim2freeze run {cloth,flip} --workdir DIR [--runs N] [--perturb] --checker PATH --evaluator PATH --scene-py PATH --rig PATH";

pub fn main(argv: &[String]) -> i32 {
    let mut pos: Vec<String> = Vec::new();
    let mut opts: BTreeMap<String, String> = BTreeMap::new();
    let mut perturb = false;
    let mut i = 0;
    while i < argv.len() {
        let a = &argv[i];
        match a.as_str() {
            "--perturb" => perturb = true,
            "--workdir" | "--runs" | "--checker" | "--evaluator" | "--scene-py" | "--rig" => {
                i += 1;
                if i >= argv.len() {
                    eprintln!("{USAGE}");
                    return 2;
                }
                opts.insert(a.clone(), argv[i].clone());
            }
            _ if a.starts_with("--") => {
                eprintln!("{USAGE}");
                return 2;
            }
            _ => pos.push(a.clone()),
        }
        i += 1;
    }
    if pos.len() != 2 || pos[0] != "run" || crate::class_channels(&pos[1]).is_none() {
        eprintln!("{USAGE}");
        return 2;
    }
    for req in [
        "--workdir",
        "--checker",
        "--evaluator",
        "--scene-py",
        "--rig",
    ] {
        if !opts.contains_key(req) {
            eprintln!("{USAGE}\nerror: the following arguments are required: {req}");
            return 2;
        }
    }
    let args = Args {
        cls: pos[1].clone(),
        workdir: PathBuf::from(&opts["--workdir"]),
        runs: opts
            .get("--runs")
            .map(|s| s.parse().unwrap_or(2))
            .unwrap_or(2),
        perturb,
        checker: opts["--checker"].clone(),
        evaluator: opts["--evaluator"].clone(),
        scene_py: opts["--scene-py"].clone(),
        rig: PathBuf::from(&opts["--rig"]),
    };
    cmd_run(&args)
}
