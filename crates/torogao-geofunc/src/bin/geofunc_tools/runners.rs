//! The probe-driving harnesses: run_gval, run_gparam, run_gcanon,
//! run_gdet1, run_gdet2, run_gcure. Each mirrors its Python original's
//! stdout and exit code; verdicts come from the probe, never from the
//! harness itself.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use torogao_geofunc::{canon, params};

use crate::manifest::{extract_cases, GoldenMode};
use crate::value::{
    parse_json, py_float_repr, py_json_dumps, py_json_dumps_ordered, py_repr, py_str, tail_chars,
    temp_dir, PResult, Value,
};

pub fn run_capture(argv: &[String], timeout_s: u64) -> PResult<(i32, String, String)> {
    run_capture_blocked(argv, timeout_s, false)
}

pub fn run_capture_blocked(
    argv: &[String],
    timeout_s: u64,
    blocked: bool,
) -> PResult<(i32, String, String)> {
    let (prog, rest): (String, Vec<String>) = if blocked {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut v = vec![exe.to_string_lossy().to_string(), "__seccomp_exec".to_string()];
        v.extend(argv.iter().cloned());
        (v[0].clone(), v[1..].to_vec())
    } else {
        (argv[0].clone(), argv[1..].to_vec())
    };
    let mut child = Command::new(&prog)
        .args(&rest)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn {prog}: {e}"))?;
    let mut out_pipe = child.stdout.take().ok_or("stdout pipe")?;
    let mut err_pipe = child.stderr.take().ok_or("stderr pipe")?;
    let t_out = std::thread::spawn(move || {
        let mut s = Vec::new();
        let _ = out_pipe.read_to_end(&mut s);
        s
    });
    let t_err = std::thread::spawn(move || {
        let mut s = Vec::new();
        let _ = err_pipe.read_to_end(&mut s);
        s
    });
    let deadline = Instant::now() + Duration::from_secs(timeout_s);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if Instant::now() > deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("timeout after {timeout_s}s: {}", argv.join(" ")));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => return Err(format!("wait: {e}")),
        }
    };
    let stdout = String::from_utf8_lossy(&t_out.join().unwrap_or_default()).to_string();
    let stderr = String::from_utf8_lossy(&t_err.join().unwrap_or_default()).to_string();
    Ok((status.code().unwrap_or(-1), stdout, stderr))
}

/// (rc, parsed stdout JSON or None, stdout+stderr) — run_gcure's probe_json.
pub fn probe_json(
    argv: &[String],
    timeout_s: u64,
    blocked: bool,
) -> PResult<(i32, Option<Value>, String)> {
    let (rc, stdout, stderr) = run_capture_blocked(argv, timeout_s, blocked)?;
    let doc = parse_json(&stdout).ok();
    Ok((rc, doc, format!("{stdout}{stderr}")))
}

fn probe_stdout_json(argv: &[String], timeout_s: u64) -> PResult<Value> {
    let (_rc, stdout, stderr) = run_capture(argv, timeout_s)?;
    parse_json(&stdout).map_err(|e| format!("probe output not JSON ({e}): {}", tail_chars(&stderr, 300)))
}

pub fn split_flags(flags: &str) -> Vec<String> {
    flags.split_whitespace().map(|s| s.to_string()).collect()
}

pub fn flag_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2)
        .find(|w| w[0] == name)
        .map(|w| w[1].clone())
}

pub fn sorted_example_dirs(space: &Path) -> Vec<PathBuf> {
    let dir = space.join("examples");
    let mut dirs: Vec<PathBuf> = match std::fs::read_dir(&dir) {
        Ok(rd) => rd.filter_map(|e| e.ok().map(|e| e.path())).collect(),
        Err(_) => Vec::new(),
    };
    dirs.sort_by(|a, b| a.to_string_lossy().cmp(&b.to_string_lossy()));
    dirs
}

fn num_eq(a: &Value, b: &Value) -> bool {
    crate::value::py_eq(a, b)
}

// ---------------------------------------------------------------------
// run_gval
// ---------------------------------------------------------------------

fn verdict_matches(expected: &str, verdict: &Value) -> bool {
    let cls = verdict
        .dict_get_str("verdict")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let external = verdict
        .dict_get_str("external_routes")
        .map(|v| v.truthy())
        .unwrap_or(false);
    match expected {
        "VALID" => cls == "VALID" && !external,
        "EXTERNAL" => cls == "VALID" && external,
        "ANY-INVALID" => cls == "INVALID" || cls == "UNCENSUSABLE",
        other => cls == other,
    }
}

pub fn gval_main(
    gh: &Path,
    space: &Path,
    probe: &str,
    exp_path: &Path,
    args: &[String],
) -> i32 {
    match gval_run(gh, space, probe, exp_path, args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("run_gval: {e}");
            1
        }
    }
}

fn gval_run(
    gh: &Path,
    space: &Path,
    probe: &str,
    exp_path: &Path,
    args: &[String],
) -> PResult<i32> {
    let dump = flag_value(args, "--dump").map(PathBuf::from);
    if let Some(d) = &dump {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let exp_src = std::fs::read_to_string(exp_path).map_err(|e| e.to_string())?;
    let expectations = parse_json(&exp_src)?;
    let cases = extract_cases(gh, GoldenMode::Gval)?;
    let tmp = temp_dir("gval")?;
    let prog_path = tmp.join("prog.py");
    let mut disagreements: Vec<Value> = Vec::new();
    for c in &cases {
        let text = match &c.text {
            Value::Str(s) => s.clone(),
            _ => return Err("case text is not a string".to_string()),
        };
        std::fs::write(&prog_path, &text).map_err(|e| e.to_string())?;
        let verdict = probe_stdout_json(
            &[
                probe.to_string(),
                "validate".to_string(),
                prog_path.to_string_lossy().to_string(),
                "--namespace".to_string(),
                c.namespace.as_str().unwrap_or("strict").to_string(),
            ],
            60,
        )?;
        if let Some(d) = &dump {
            let case_doc = Value::Dict(vec![
                (Value::Str("id".to_string()), c.id.clone()),
                (Value::Str("namespace".to_string()), c.namespace.clone()),
                (Value::Str("extra".to_string()), Value::Bool(c.extra)),
                (Value::Str("golden_ok".to_string()), Value::Bool(c.golden_ok)),
                (Value::Str("golden_kind".to_string()), c.golden_kind.clone()),
                (Value::Str("golden_error".to_string()), c.golden_error.clone()),
            ]);
            let doc = Value::Dict(vec![
                (Value::Str("case".to_string()), case_doc),
                (Value::Str("verdict".to_string()), verdict.clone()),
            ]);
            let id = c.id.as_str().unwrap_or("case");
            std::fs::write(d.join(format!("{id}.json")), py_json_dumps_ordered(&doc, true))
                .map_err(|e| e.to_string())?;
        }
        let rendered = verdict
            .dict_get_str("rendered")
            .cloned()
            .unwrap_or(Value::None);
        let mut exp = expectations.dict_get(&c.id).cloned();
        if let Some(Value::Dict(_)) = &exp {
            exp = exp
                .as_ref()
                .and_then(|d| d.dict_get_str("expect"))
                .cloned();
        }
        match exp {
            None => {
                disagreements.push(Value::Tuple(vec![
                    c.id.clone(),
                    Value::Str("no expectation recorded".to_string()),
                    rendered,
                ]));
            }
            Some(e) => {
                let exp_s = e.as_str().unwrap_or("").to_string();
                if !verdict_matches(&exp_s, &verdict) {
                    disagreements.push(Value::Tuple(vec![
                        c.id.clone(),
                        Value::Str(format!("expected {exp_s}")),
                        rendered,
                        c.golden_kind.clone(),
                        c.golden_error.clone(),
                    ]));
                }
            }
        }
    }
    let mut example_failures: Vec<Value> = Vec::new();
    for d in sorted_example_dirs(space) {
        let pred = d.join("pred.py");
        if !pred.exists() {
            continue;
        }
        let v = probe_stdout_json(
            &[
                probe.to_string(),
                "validate".to_string(),
                pred.to_string_lossy().to_string(),
            ],
            60,
        )?;
        if v.dict_get_str("verdict").and_then(|x| x.as_str()) != Some("VALID") {
            let name = d
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            example_failures.push(Value::Tuple(vec![
                Value::Str(name),
                v.dict_get_str("rendered").cloned().unwrap_or(Value::None),
            ]));
        }
    }
    println!(
        "cases: {}; disagreements: {}",
        cases.len(),
        disagreements.len()
    );
    for d in &disagreements {
        println!("  DISAGREE {}", py_repr(d));
    }
    println!("examples failing VALID: {}", example_failures.len());
    for d in &example_failures {
        println!("  EXAMPLE {}", py_repr(d));
    }
    let _ = std::fs::remove_dir_all(&tmp);
    if !disagreements.is_empty() || !example_failures.is_empty() {
        println!("RUN INVALID");
        return Ok(1);
    }
    println!("RUN PASS");
    Ok(0)
}

// ---------------------------------------------------------------------
// run_gparam
// ---------------------------------------------------------------------

pub fn gparam_main(gh: &Path, space: &Path, probe: &str) -> i32 {
    match gparam_run(gh, space, probe) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("run_gparam: {e}");
            1
        }
    }
}

fn probe_apply(
    probe: &str,
    file: &Path,
    sets: &[(String, f64)],
) -> PResult<String> {
    let mut cmd = vec![
        probe.to_string(),
        "params".to_string(),
        file.to_string_lossy().to_string(),
    ];
    for (k, v) in sets {
        cmd.push("--set".to_string());
        cmd.push(format!("{}={}", k, py_float_repr(*v)));
    }
    let (rc, stdout, stderr) = run_capture(&cmd, 60)?;
    if rc != 0 {
        return Err(format!("probe apply failed: {stderr}"));
    }
    Ok(stdout)
}

fn gparam_run(gh: &Path, space: &Path, probe: &str) -> PResult<i32> {
    let mut texts: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    for d in sorted_example_dirs(space) {
        let pred = d.join("pred.py");
        if pred.exists() {
            let name = d
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            texts.insert(
                format!("example:{name}"),
                std::fs::read_to_string(&pred).map_err(|e| e.to_string())?,
            );
        }
    }
    for c in extract_cases(gh, GoldenMode::Gval)? {
        if let (Value::Str(id), Value::Str(text)) = (&c.id, &c.text) {
            texts.insert(format!("case:{id}"), text.clone());
        }
    }
    let tmp = temp_dir("gparam")?;
    let f = tmp.join("prog.py");
    let f2 = tmp.join("prog2.py");
    let mut problems: Vec<Value> = Vec::new();
    let mut n_param_texts = 0usize;
    let mut n_params = 0usize;
    let mut noncanonical: Vec<Value> = Vec::new();

    for (name, text) in &texts {
        let (py_params, _) = params::find_params(text, 10_000);
        if py_params.is_empty() {
            continue;
        }
        n_param_texts += 1;
        n_params += py_params.len();
        std::fs::write(&f, text).map_err(|e| e.to_string())?;
        let doc = probe_stdout_json(
            &[
                probe.to_string(),
                "params".to_string(),
                f.to_string_lossy().to_string(),
            ],
            60,
        )?;
        let rs_params = doc
            .dict_get_str("params")
            .cloned()
            .unwrap_or(Value::List(Vec::new()));
        let rs_items = match &rs_params {
            Value::List(items) => items.clone(),
            _ => Vec::new(),
        };
        if rs_items.len() != py_params.len() {
            problems.push(Value::Tuple(vec![
                Value::Str(name.clone()),
                Value::Str(format!(
                    "param count {} vs publisher {}",
                    rs_items.len(),
                    py_params.len()
                )),
            ]));
            continue;
        }
        for (rp, pp) in rs_items.iter().zip(py_params.iter()) {
            let want: Vec<(&str, Value)> = vec![
                ("key", Value::Str(pp.key.clone())),
                ("value", Value::Float(pp.value)),
                ("is_int", Value::Bool(pp.is_int)),
                ("start", Value::Int(pp.start as i64)),
                ("end", Value::Int(pp.end as i64)),
                ("minimum", Value::Float(pp.minimum)),
                ("maximum", Value::Float(pp.maximum)),
                ("step", Value::Float(pp.step)),
                ("line", Value::Int(pp.line as i64)),
            ];
            for (k, v) in want {
                let got = rp.dict_get_str(k).cloned().unwrap_or(Value::None);
                if !num_eq(&got, &v) {
                    problems.push(Value::Tuple(vec![
                        Value::Str(name.clone()),
                        Value::Str(format!(
                            "{}.{k}: host {} vs publisher {}",
                            pp.key,
                            py_repr(&got),
                            py_repr(&v)
                        )),
                    ]));
                }
            }
        }
        // identity apply, both implementations
        let own: Vec<(String, f64)> = py_params.iter().map(|p| (p.key.clone(), p.value)).collect();
        let rs_out = match probe_apply(probe, &f, &own) {
            Ok(s) => s,
            Err(e) => {
                problems.push(Value::Tuple(vec![
                    Value::Str(name.clone()),
                    Value::Str(format!("host identity apply failed: {e}")),
                ]));
                continue;
            }
        };
        let values: Vec<Option<f64>> = py_params.iter().map(|p| Some(p.value)).collect();
        let py_out = params::apply_params(text, &py_params, &values)
            .map_err(|e| format!("publisher apply_params failed: {e}"))?;
        if rs_out != py_out {
            problems.push(Value::Tuple(vec![
                Value::Str(name.clone()),
                Value::Str("identity apply: host output != publisher output".to_string()),
            ]));
        }
        if rs_out != *text {
            noncanonical.push(Value::Str(name.clone()));
        }
        // planted constant change on the first parameter
        let p0 = &py_params[0];
        let new_value = p0.value + if p0.is_int { 1.0 } else { 0.125 };
        let rs_changed = probe_apply(probe, &f, &[(p0.key.clone(), new_value)])?;
        let mut changed_values: Vec<Option<f64>> = values.clone();
        changed_values[0] = Some(new_value);
        let py_changed = params::apply_params(text, &py_params, &changed_values)
            .map_err(|e| format!("publisher apply_params failed: {e}"))?;
        if rs_changed != py_changed {
            problems.push(Value::Tuple(vec![
                Value::Str(name.clone()),
                Value::Str("planted change: host output != publisher output".to_string()),
            ]));
        }
        std::fs::write(&f2, &rs_changed).map_err(|e| e.to_string())?;
        let constants = probe_stdout_json(
            &[
                probe.to_string(),
                "constants-check".to_string(),
                f.to_string_lossy().to_string(),
                f2.to_string_lossy().to_string(),
            ],
            60,
        )?;
        if !constants
            .dict_get_str("only_constants_changed")
            .map(|v| v.truthy())
            .unwrap_or(false)
        {
            problems.push(Value::Tuple(vec![
                Value::Str(name.clone()),
                Value::Str("only_constants_changed False on a constant-only change".to_string()),
            ]));
        }
        // planted non-constant change
        let mutated = if rs_changed.contains("gf.") {
            rs_changed.replacen("gf.", "gx.", 1)
        } else {
            format!("{rs_changed}\nX = 1\n")
        };
        std::fs::write(&f2, &mutated).map_err(|e| e.to_string())?;
        let constants2 = probe_stdout_json(
            &[
                probe.to_string(),
                "constants-check".to_string(),
                f.to_string_lossy().to_string(),
                f2.to_string_lossy().to_string(),
            ],
            60,
        )?;
        if constants2
            .dict_get_str("only_constants_changed")
            .map(|v| v.truthy())
            .unwrap_or(false)
        {
            problems.push(Value::Tuple(vec![
                Value::Str(name.clone()),
                Value::Str("only_constants_changed True on a non-constant change".to_string()),
            ]));
        }
    }
    println!(
        "parameterised programmes: {n_param_texts}; parameters compared: {n_params}"
    );
    println!(
        "identity apply not byte-identical (non-canonical literal): {} {}",
        noncanonical.len(),
        py_repr(&Value::List(noncanonical))
    );
    println!("problems: {}", problems.len());
    for p in &problems {
        println!("  PROBLEM {}", py_repr(p));
    }
    let _ = std::fs::remove_dir_all(&tmp);
    if problems.is_empty() {
        println!("RUN PASS");
        Ok(0)
    } else {
        println!("RUN INVALID");
        Ok(1)
    }
}

// ---------------------------------------------------------------------
// run_gcanon
// ---------------------------------------------------------------------

type Mat4 = [[f64; 4]; 4];

fn mat_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0f64; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            out[i][j] = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

fn node_local_matrix(node: &Value) -> Mat4 {
    if let Some(Value::List(items)) = node.dict_get_str("matrix") {
        let v: Vec<f64> = items.iter().filter_map(|x| x.as_f64()).collect();
        if v.len() == 16 {
            return [
                [v[0], v[4], v[8], v[12]],
                [v[1], v[5], v[9], v[13]],
                [v[2], v[6], v[10], v[14]],
                [v[3], v[7], v[11], v[15]],
            ];
        }
    }
    let get3 = |key: &str, default: [f64; 3]| -> [f64; 3] {
        match node.dict_get_str(key) {
            Some(Value::List(items)) if items.len() == 3 => {
                let v: Vec<f64> = items.iter().filter_map(|x| x.as_f64()).collect();
                if v.len() == 3 {
                    return [v[0], v[1], v[2]];
                }
                default
            }
            _ => default,
        }
    };
    let t = get3("translation", [0.0, 0.0, 0.0]);
    let s = get3("scale", [1.0, 1.0, 1.0]);
    let r: [f64; 4] = match node.dict_get_str("rotation") {
        Some(Value::List(items)) if items.len() == 4 => {
            let v: Vec<f64> = items.iter().filter_map(|x| x.as_f64()).collect();
            [v[0], v[1], v[2], v[3]]
        }
        _ => [0.0, 0.0, 0.0, 1.0],
    };
    let (x, y, z, w) = (r[0], r[1], r[2], r[3]);
    let rot = [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - z * w),
            2.0 * (x * z + y * w),
        ],
        [
            2.0 * (x * y + z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - x * w),
        ],
        [
            2.0 * (x * z - y * w),
            2.0 * (y * z + x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ];
    [
        [rot[0][0] * s[0], rot[0][1] * s[1], rot[0][2] * s[2], t[0]],
        [rot[1][0] * s[0], rot[1][1] * s[1], rot[1][2] * s[2], t[1]],
        [rot[2][0] * s[0], rot[2][1] * s[1], rot[2][2] * s[2], t[2]],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

pub fn glb_json_doc(path: &Path) -> PResult<(Value, Vec<u8>)> {
    let data = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if data.len() < 20 || &data[0..4] != b"glTF" {
        return Err(format!("{} is not a GLB", path.display()));
    }
    let json_len = u32::from_le_bytes([data[12], data[13], data[14], data[15]]) as usize;
    let json_text = String::from_utf8_lossy(&data[20..20 + json_len]).to_string();
    let doc = parse_json(&json_text)?;
    Ok((doc, data))
}

fn world_bbox(glb_path: &Path) -> PResult<([f64; 3], [f64; 3])> {
    let (doc, _data) = glb_json_doc(glb_path)?;
    let accessors = doc.dict_get_str("accessors").cloned().unwrap_or(Value::List(Vec::new()));
    let nodes = doc.dict_get_str("nodes").cloned().unwrap_or(Value::List(Vec::new()));
    let meshes = doc.dict_get_str("meshes").cloned().unwrap_or(Value::List(Vec::new()));
    let acc_items = match &accessors {
        Value::List(l) => l.clone(),
        _ => Vec::new(),
    };
    let node_items = match &nodes {
        Value::List(l) => l.clone(),
        _ => Vec::new(),
    };
    let mesh_items = match &meshes {
        Value::List(l) => l.clone(),
        _ => Vec::new(),
    };
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    fn visit(
        idx: usize,
        parent: &Mat4,
        nodes: &[Value],
        meshes: &[Value],
        accessors: &[Value],
        lo: &mut [f64; 3],
        hi: &mut [f64; 3],
    ) {
        let node = &nodes[idx];
        let m = mat_mul(parent, &node_local_matrix(node));
        if let Some(mesh_idx) = node.dict_get_str("mesh").and_then(|v| v.as_i64()) {
            if let Some(mesh) = mesh_items_get(meshes, mesh_idx) {
                if let Some(Value::List(prims)) = mesh.dict_get_str("primitives") {
                    for prim in prims {
                        let acc_idx = prim
                            .dict_get_str("attributes")
                            .and_then(|a| a.dict_get_str("POSITION"))
                            .and_then(|v| v.as_i64());
                        if let Some(ai) = acc_idx {
                            if let Some(acc) = accessors.get(ai as usize) {
                                let mn = acc.dict_get_str("min").cloned().unwrap_or(Value::None);
                                let mx = acc.dict_get_str("max").cloned().unwrap_or(Value::None);
                                if let (Value::List(mnv), Value::List(mxv)) = (&mn, &mx) {
                                    let mnv: Vec<f64> =
                                        mnv.iter().filter_map(|x| x.as_f64()).collect();
                                    let mxv: Vec<f64> =
                                        mxv.iter().filter_map(|x| x.as_f64()).collect();
                                    for cx in [mnv[0], mxv[0]] {
                                        for cy in [mnv[1], mxv[1]] {
                                            for cz in [mnv[2], mxv[2]] {
                                                let p = [cx, cy, cz];
                                                for i in 0..3 {
                                                    let w = m[i][0] * p[0]
                                                        + m[i][1] * p[1]
                                                        + m[i][2] * p[2]
                                                        + m[i][3];
                                                    if w < lo[i] {
                                                        lo[i] = w;
                                                    }
                                                    if w > hi[i] {
                                                        hi[i] = w;
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(Value::List(children)) = node.dict_get_str("children") {
            for c in children {
                if let Some(ci) = c.as_i64() {
                    visit(ci as usize, &m, nodes, meshes, accessors, lo, hi);
                }
            }
        }
    }
    fn mesh_items_get(meshes: &[Value], idx: i64) -> Option<&Value> {
        meshes.get(idx as usize)
    }
    let ident: Mat4 = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let scenes = doc.dict_get_str("scenes").cloned().unwrap_or(Value::List(Vec::new()));
    let scene_idx = doc.dict_get_str("scene").and_then(|v| v.as_i64()).unwrap_or(0);
    if let Value::List(scene_list) = &scenes {
        if let Some(scene) = scene_list.get(scene_idx as usize) {
            if let Some(Value::List(roots)) = scene.dict_get_str("nodes") {
                for r in roots {
                    if let Some(ri) = r.as_i64() {
                        visit(ri as usize, &ident, &node_items, &mesh_items, &acc_items, &mut lo, &mut hi);
                    }
                }
            }
        }
    }
    Ok((lo, hi))
}

pub fn gcanon_main(space: &Path, probe: &str) -> i32 {
    match gcanon_run(space, probe) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("run_gcanon: {e}");
            1
        }
    }
}

fn gcanon_run(space: &Path, probe: &str) -> PResult<i32> {
    let mut problems: Vec<Value> = Vec::new();
    let mut n = 0usize;
    for d in sorted_example_dirs(space) {
        let glb = d.join("pred.glb");
        if !glb.exists() {
            continue;
        }
        n += 1;
        let (lo, hi) = world_bbox(&glb)?;
        let (center, scale) = canon::norm_from_bounds(lo, hi);
        let want = canon::compose_norm_matrix(center, scale);
        let join = |v: &[f64; 3]| {
            v.iter()
                .map(|x| py_float_repr(*x))
                .collect::<Vec<_>>()
                .join(",")
        };
        let got = probe_stdout_json(
            &[
                probe.to_string(),
                "canon".to_string(),
                "--min".to_string(),
                join(&lo),
                "--max".to_string(),
                join(&hi),
            ],
            60,
        )?;
        let want_bits: Vec<Value> = want
            .iter()
            .flatten()
            .map(|v| Value::Str(format!("{:016x}", v.to_bits())))
            .collect();
        let got_bits = got
            .dict_get_str("matrix_bits")
            .cloned()
            .unwrap_or(Value::None);
        if got_bits != Value::List(want_bits.clone()) {
            problems.push(Value::Tuple(vec![
                Value::Str(
                    d.file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default(),
                ),
                Value::Str("matrix bits differ".to_string()),
                Value::Dict(vec![
                    (Value::Str("want".to_string()), Value::List(want_bits)),
                    (Value::Str("got".to_string()), got_bits),
                    (
                        Value::Str("bbox".to_string()),
                        Value::Tuple(vec![
                            Value::List(lo.iter().map(|x| Value::Float(*x)).collect()),
                            Value::List(hi.iter().map(|x| Value::Float(*x)).collect()),
                        ]),
                    ),
                ]),
            ]));
        }
        let got_center = got.dict_get_str("center").cloned().unwrap_or(Value::None);
        let want_center = Value::List(center.iter().map(|x| Value::Float(*x)).collect());
        let got_scale = got.dict_get_str("scale").cloned().unwrap_or(Value::None);
        if !num_eq(&got_center, &want_center) || !num_eq(&got_scale, &Value::Float(scale)) {
            problems.push(Value::Tuple(vec![
                Value::Str(
                    d.file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default(),
                ),
                Value::Str("center/scale differ".to_string()),
            ]));
        }
    }
    println!("reference GLBs compared: {n}; problems: {}", problems.len());
    for p in &problems {
        println!("  PROBLEM {}", py_repr(p));
    }
    if problems.is_empty() {
        println!("RUN PASS");
        Ok(0)
    } else {
        println!("RUN INVALID");
        Ok(1)
    }
}

// ---------------------------------------------------------------------
// run_gdet1 / run_gdet2
// ---------------------------------------------------------------------

fn det_probe_run(
    probe: &str,
    flags: &[String],
    pred: &Path,
    slug: &str,
    namespace: Option<&str>,
) -> PResult<Value> {
    let mut cmd = vec![
        probe.to_string(),
        "run".to_string(),
        pred.to_string_lossy().to_string(),
        "--seed-key".to_string(),
        slug.to_string(),
    ];
    if let Some(ns) = namespace {
        cmd.push("--namespace".to_string());
        cmd.push(ns.to_string());
    }
    cmd.extend(flags.iter().cloned());
    let (rc, stdout, stderr) = run_capture(&cmd, 900)?;
    if rc != 0 {
        return Ok(Value::Dict(vec![
            (Value::Str("class".to_string()), Value::Str("PROBE-ERROR".to_string())),
            (
                Value::Str("error".to_string()),
                Value::Str(tail_chars(&stderr, 400)),
            ),
            (Value::Str("sha256".to_string()), Value::None),
            (Value::Str("seed_literal".to_string()), Value::None),
        ]));
    }
    let doc = parse_json(&stdout)?;
    let rec = doc.dict_get_str("record").cloned().unwrap_or(Value::Dict(Vec::new()));
    Ok(Value::Dict(vec![
        (
            Value::Str("class".to_string()),
            doc.dict_get_str("class").cloned().unwrap_or(Value::None),
        ),
        (
            Value::Str("sha256".to_string()),
            rec.dict_get_str("glb_sha256").cloned().unwrap_or(Value::None),
        ),
        (
            Value::Str("seed_literal".to_string()),
            rec.dict_get_str("seed_literal").cloned().unwrap_or(Value::None),
        ),
        (
            Value::Str("error".to_string()),
            rec.dict_get_str("error").cloned().unwrap_or(Value::Str(String::new())),
        ),
    ]))
}

pub fn gdet1_main(space: &Path, probe: &str, exp_path: &Path, args: &[String]) -> i32 {
    match gdet1_run(space, probe, exp_path, args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("run_gdet1: {e}");
            1
        }
    }
}

fn gdet1_run(space: &Path, probe: &str, exp_path: &Path, args: &[String]) -> PResult<i32> {
    let exp_src = std::fs::read_to_string(exp_path).map_err(|e| e.to_string())?;
    let expectations = parse_json(&exp_src)?;
    let flags = flag_value(args, "--bridge-flags")
        .map(|s| split_flags(&s))
        .unwrap_or_default();
    let mut problems: Vec<Value> = Vec::new();
    let mut permissive_only: Vec<Value> = Vec::new();
    let mut rows: Vec<(String, String, Value)> = Vec::new();
    for d in sorted_example_dirs(space) {
        let slug = d
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let pred = d.join("pred.py");
        if !pred.exists() {
            continue;
        }
        let want = expectations.dict_get_str(&slug).cloned();
        if want.is_none() {
            problems.push(Value::Tuple(vec![
                Value::Str(slug.clone()),
                Value::Str("no expectation recorded".to_string()),
            ]));
            continue;
        }
        let want = want.unwrap();
        let mut r1 = det_probe_run(probe, &flags, &pred, &slug, Some("strict"))?;
        let mut mode = "strict";
        if r1.dict_get_str("class").and_then(|v| v.as_str()) != Some("OK") {
            let rp = det_probe_run(probe, &flags, &pred, &slug, Some("permissive"))?;
            if rp.dict_get_str("class").and_then(|v| v.as_str()) == Some("OK") {
                permissive_only.push(Value::Str(slug.clone()));
                r1 = rp;
                mode = "permissive";
            } else {
                problems.push(Value::Tuple(vec![
                    Value::Str(slug.clone()),
                    Value::Str(format!(
                        "strict: {} ({}); permissive: {} ({})",
                        py_str(r1.dict_get_str("class").unwrap_or(&Value::None)),
                        py_str(r1.dict_get_str("error").unwrap_or(&Value::None)),
                        py_str(rp.dict_get_str("class").unwrap_or(&Value::None)),
                        py_str(rp.dict_get_str("error").unwrap_or(&Value::None)),
                    )),
                ]));
                continue;
            }
        }
        let r2 = det_probe_run(probe, &flags, &pred, &slug, Some(mode))?;
        if r2.dict_get_str("class").and_then(|v| v.as_str()) != Some("OK") {
            problems.push(Value::Tuple(vec![
                Value::Str(slug.clone()),
                Value::Str(format!(
                    "second run failed: {} ({})",
                    py_str(r2.dict_get_str("class").unwrap_or(&Value::None)),
                    py_str(r2.dict_get_str("error").unwrap_or(&Value::None)),
                )),
            ]));
            continue;
        }
        let h1 = r1.dict_get_str("sha256").cloned().unwrap_or(Value::None);
        let h2 = r2.dict_get_str("sha256").cloned().unwrap_or(Value::None);
        if h1 != h2 {
            problems.push(Value::Tuple(vec![
                Value::Str(slug.clone()),
                Value::Str(format!(
                    "twin-run differs: {} vs {}",
                    py_str(&h1),
                    py_str(&h2)
                )),
            ]));
        }
        if h1 != want {
            problems.push(Value::Tuple(vec![
                Value::Str(slug.clone()),
                Value::Str(format!(
                    "hash {} != shipped expectation {}",
                    py_str(&h1),
                    py_str(&want)
                )),
            ]));
        }
        rows.push((slug, mode.to_string(), h1));
    }
    for (slug, mode, h) in &rows {
        println!("  {slug}: mode={mode} sha256={}", py_str(h));
    }
    println!(
        "examples: {} ok; permissive-only: {}",
        rows.len(),
        py_repr(&Value::List(permissive_only))
    );
    println!("problems: {}", problems.len());
    for p in &problems {
        println!("  PROBLEM {}", py_repr(p));
    }
    if problems.is_empty() {
        println!("RUN PASS");
        Ok(0)
    } else {
        println!("RUN INVALID");
        Ok(1)
    }
}

pub fn gdet2_main(fixture: &Path, probe: &str, args: &[String]) -> i32 {
    match gdet2_run(fixture, probe, args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("run_gdet2: {e}");
            1
        }
    }
}

fn seed_for(key: &str) -> i64 {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(key.as_bytes());
    let digest = h.finalize();
    i64::from(u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]))
}

fn gdet2_run(fixture: &Path, probe: &str, args: &[String]) -> PResult<i32> {
    let flags = flag_value(args, "--bridge-flags")
        .map(|s| split_flags(&s))
        .unwrap_or_default();
    let mut problems: Vec<Value> = Vec::new();
    let a1 = det_probe_run(probe, &flags, fixture, "gdet2-key-a", None)?;
    let a2 = det_probe_run(probe, &flags, fixture, "gdet2-key-a", None)?;
    let b1 = det_probe_run(probe, &flags, fixture, "gdet2-key-b", None)?;
    for (name, r) in [("A1", &a1), ("A2", &a2), ("B1", &b1)] {
        if r.dict_get_str("class").and_then(|v| v.as_str()) != Some("OK") {
            problems.push(Value::Tuple(vec![
                Value::Str(name.to_string()),
                Value::Str(format!(
                    "run failed: {} ({})",
                    py_str(r.dict_get_str("class").unwrap_or(&Value::None)),
                    py_str(r.dict_get_str("error").unwrap_or(&Value::None)),
                )),
            ]));
        }
    }
    if problems.is_empty() {
        let ha = a1.dict_get_str("sha256").cloned().unwrap_or(Value::None);
        let ha2 = a2.dict_get_str("sha256").cloned().unwrap_or(Value::None);
        let hb = b1.dict_get_str("sha256").cloned().unwrap_or(Value::None);
        if ha != ha2 {
            problems.push(Value::Tuple(vec![
                Value::Str("twin".to_string()),
                Value::Str(format!(
                    "same key differs: {} vs {}",
                    py_str(&ha),
                    py_str(&ha2)
                )),
            ]));
        }
        if ha == hb {
            problems.push(Value::Tuple(vec![
                Value::Str("seed".to_string()),
                Value::Str(
                    "different keys produced identical GLBs: the seed does not govern the draws"
                        .to_string(),
                ),
            ]));
        }
        for (name, r, key) in [
            ("A1", &a1, "gdet2-key-a"),
            ("A2", &a2, "gdet2-key-a"),
            ("B1", &b1, "gdet2-key-b"),
        ] {
            let lit = r.dict_get_str("seed_literal").cloned().unwrap_or(Value::None);
            if !num_eq(&lit, &Value::Int(seed_for(key))) {
                problems.push(Value::Tuple(vec![
                    Value::Str(name.to_string()),
                    Value::Str(format!(
                        "seed_literal {} != seed_for({key}) = {}",
                        py_str(&lit),
                        seed_for(key)
                    )),
                ]));
            }
        }
    }
    println!(
        "A: {}  B: {}",
        py_str(a1.dict_get_str("sha256").unwrap_or(&Value::None)),
        py_str(b1.dict_get_str("sha256").unwrap_or(&Value::None))
    );
    println!("problems: {}", problems.len());
    for p in &problems {
        println!("  PROBLEM {}", py_repr(p));
    }
    if problems.is_empty() {
        println!("RUN PASS");
        Ok(0)
    } else {
        println!("RUN INVALID");
        Ok(1)
    }
}

// ---------------------------------------------------------------------
// run_gcure (with the seccomp launcher)
// ---------------------------------------------------------------------

#[repr(C)]
struct SockFilter {
    code: u16,
    jt: u8,
    jf: u8,
    k: u32,
}

#[repr(C)]
struct SockFprog {
    len: u16,
    filter: *const SockFilter,
}

/// Install the Landlock-blocking seccomp filter in this process.
/// Called by the hidden __seccomp_exec verb right before exec.
pub fn install_landlock_block() -> Result<(), String> {
    const SECCOMP_RET_ERRNO: u32 = 0x0005_0000;
    const SECCOMP_RET_ALLOW: u32 = 0x7fff_0000;
    let mut prog: Vec<SockFilter> = Vec::new();
    prog.push(SockFilter { code: 0x20, jt: 0, jf: 0, k: 0 });
    for nr in [444u32, 445, 446] {
        prog.push(SockFilter { code: 0x15, jt: 0, jf: 1, k: nr });
        prog.push(SockFilter {
            code: 0x06,
            jt: 0,
            jf: 0,
            k: SECCOMP_RET_ERRNO | 1,
        });
    }
    prog.push(SockFilter {
        code: 0x06,
        jt: 0,
        jf: 0,
        k: SECCOMP_RET_ALLOW,
    });
    let fprog = SockFprog {
        len: prog.len() as u16,
        filter: prog.as_ptr(),
    };
    unsafe {
        if libc::prctl(38, 1, 0, 0, 0) != 0 {
            return Err("prctl(NO_NEW_PRIVS) failed".to_string());
        }
        if libc::prctl(22, 2, &fprog as *const SockFprog as usize, 0, 0) != 0 {
            return Err("prctl(SECCOMP) failed".to_string());
        }
    }
    std::mem::forget(prog);
    Ok(())
}

pub fn gcure_main(probe: &str, work: &Path, args: &[String]) -> i32 {
    match gcure_run(probe, work, args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("run_gcure: {e}");
            1
        }
    }
}

fn gcure_run(probe: &str, work: &Path, args: &[String]) -> PResult<i32> {
    std::fs::create_dir_all(work).map_err(|e| e.to_string())?;
    let flags = flag_value(args, "--bridge-flags")
        .map(|s| split_flags(&s))
        .unwrap_or_default();
    let mut problems: Vec<Value> = Vec::new();
    let with_flags = |base: Vec<String>| -> Vec<String> {
        let mut v = base;
        v.extend(flags.iter().cloned());
        v
    };

    // (a) G1
    let (rc, doc, raw) = probe_json(
        &with_flags(vec![probe.to_string(), "doctor".to_string()]),
        300,
        true,
    )?;
    let doctor_refused = rc != 0
        || doc
            .as_ref()
            .and_then(|d| d.dict_get_str("class"))
            .and_then(|v| v.as_str())
            == Some("INFRA")
        || raw.contains("sandbox-unavailable");
    if !doctor_refused {
        problems.push(Value::Tuple(vec![
            Value::Str("G1-doctor".to_string()),
            Value::Str(format!(
                "doctor did not refuse under blocked Landlock: rc={rc} out={}",
                tail_chars(&raw, raw.chars().count().min(200))
            )),
        ]));
    }
    let tiny = work.join("tiny_prog.py");
    std::fs::write(&tiny, "def geometry():\n    return gf.box(.3, .3, .3)\n")
        .map_err(|e| e.to_string())?;
    let (_rc, doc, raw) = probe_json(
        &with_flags(vec![
            probe.to_string(),
            "run".to_string(),
            tiny.to_string_lossy().to_string(),
            "--seed-key".to_string(),
            "gcure".to_string(),
        ]),
        300,
        true,
    )?;
    let run_refused = match &doc {
        Some(d) => {
            d.dict_get_str("class").and_then(|v| v.as_str()) == Some("INFRA")
                && py_json_dumps(d, true).contains("sandbox-unavailable")
        }
        None => false,
    };
    if !run_refused {
        problems.push(Value::Tuple(vec![
            Value::Str("G1-run".to_string()),
            Value::Str(format!(
                "run not refused as sandbox-unavailable: rc={_rc} out={}",
                raw.chars().take(300).collect::<String>()
            )),
        ]));
    }
    println!(
        "G1: doctor refused={}; run refused={}",
        py_str(&Value::Bool(doctor_refused)),
        py_str(&Value::Bool(run_refused))
    );

    // (b) G3
    let big = work.join("over_faces.stl");
    write_grid_stl(&big)?;
    let (_rc, doc, raw) = probe_json(
        &with_flags(vec![
            probe.to_string(),
            "prepare".to_string(),
            big.to_string_lossy().to_string(),
        ]),
        900,
        false,
    )?;
    let rec = doc
        .as_ref()
        .and_then(|d| d.dict_get_str("record"))
        .cloned()
        .unwrap_or(Value::Dict(Vec::new()));
    let class_of = doc
        .as_ref()
        .and_then(|d| d.dict_get_str("class"))
        .cloned()
        .unwrap_or(Value::None);
    if class_of.as_str() != Some("OVER-CAP") {
        problems.push(Value::Tuple(vec![
            Value::Str("G3-faces".to_string()),
            Value::Str(format!(
                "expected OVER-CAP, got {}: {}",
                py_str(&class_of),
                raw.chars().take(200).collect::<String>()
            )),
        ]));
    }
    let rlimit = rec.dict_get_str("rlimit_data_bytes").cloned().unwrap_or(Value::None);
    if !num_eq(&rlimit, &Value::Int(4 * 1024i64.pow(3))) {
        problems.push(Value::Tuple(vec![
            Value::Str("G3-rlimit".to_string()),
            Value::Str(format!(
                "rlimit read-back missing/wrong: {}",
                py_repr(&rlimit)
            )),
        ]));
    }
    println!(
        "G3: over-face class={}; rlimit_data_bytes={}",
        py_str(&class_of),
        py_str(&rlimit)
    );

    let small = work.join("one_tri.stl");
    write_one_tri_stl(&small)?;
    let (_rc, doc, raw) = probe_json(
        &with_flags(vec![
            probe.to_string(),
            "prepare".to_string(),
            small.to_string_lossy().to_string(),
        ]),
        900,
        false,
    )?;
    let class_of = doc
        .as_ref()
        .and_then(|d| d.dict_get_str("class"))
        .cloned()
        .unwrap_or(Value::None);
    let has_glb = doc
        .as_ref()
        .and_then(|d| d.dict_get_str("glb"))
        .map(|v| v.truthy())
        .unwrap_or(false);
    if class_of.as_str() != Some("OK") || !has_glb {
        problems.push(Value::Tuple(vec![
            Value::Str("G3-control".to_string()),
            Value::Str(format!(
                "one-triangle STL did not prepare OK: {}",
                raw.chars().take(200).collect::<String>()
            )),
        ]));
    }
    println!("G3 control: class={}", py_str(&class_of));

    let txt = work.join("notes.txt");
    std::fs::write(&txt, "not a mesh").map_err(|e| e.to_string())?;
    let (_rc, doc, raw) = probe_json(
        &with_flags(vec![
            probe.to_string(),
            "prepare".to_string(),
            txt.to_string_lossy().to_string(),
        ]),
        900,
        false,
    )?;
    let class_of = doc
        .as_ref()
        .and_then(|d| d.dict_get_str("class"))
        .cloned()
        .unwrap_or(Value::None);
    if class_of.as_str() != Some("REFUSAL") {
        problems.push(Value::Tuple(vec![
            Value::Str("G3-extension".to_string()),
            Value::Str(format!(
                ".txt upload not REFUSAL: {}",
                raw.chars().take(200).collect::<String>()
            )),
        ]));
    }
    println!("G3 extension: class={}", py_str(&class_of));

    // (c) G4
    let heavy = work.join("over_cap.py");
    std::fs::write(
        &heavy,
        "def geometry():\n    return gf.sphere(1, segments=1100, rings=550)\n",
    )
    .map_err(|e| e.to_string())?;
    let (_rc, doc, raw) = probe_json(
        &with_flags(vec![
            probe.to_string(),
            "run".to_string(),
            heavy.to_string_lossy().to_string(),
            "--seed-key".to_string(),
            "gcure-heavy".to_string(),
        ]),
        900,
        false,
    )?;
    let rec = doc
        .as_ref()
        .and_then(|d| d.dict_get_str("record"))
        .cloned()
        .unwrap_or(Value::Dict(Vec::new()));
    let class_of = doc
        .as_ref()
        .and_then(|d| d.dict_get_str("class"))
        .cloned()
        .unwrap_or(Value::None);
    if class_of.as_str() != Some("OVER-CAP") {
        problems.push(Value::Tuple(vec![
            Value::Str("G4-class".to_string()),
            Value::Str(format!(
                "expected OVER-CAP, got {}: {}",
                py_str(&class_of),
                raw.chars().take(200).collect::<String>()
            )),
        ]));
    }
    if let Some(d) = &doc {
        if !matches!(d.dict_get_str("glb"), None | Some(Value::None)) {
            problems.push(Value::Tuple(vec![
                Value::Str("G4-downstream".to_string()),
                Value::Str("an over-cap GLB was handed downstream".to_string()),
            ]));
        }
    }
    let q = rec.dict_get_str("quarantined_to").cloned().unwrap_or(Value::None);
    let q_ok = match &q {
        Value::Str(p) => Path::new(p).exists(),
        _ => false,
    };
    if !q_ok {
        problems.push(Value::Tuple(vec![
            Value::Str("G4-quarantine".to_string()),
            Value::Str(format!(
                "quarantine-by-move not evidenced: {}",
                py_repr(&q)
            )),
        ]));
    }
    println!(
        "G4: class={}; quarantined_to={}",
        py_str(&class_of),
        py_str(&q)
    );

    println!("problems: {}", problems.len());
    for p in &problems {
        println!("  PROBLEM {}", py_repr(p));
    }
    if problems.is_empty() {
        println!("RUN PASS");
        Ok(0)
    } else {
        println!("RUN INVALID");
        Ok(1)
    }
}

fn write_grid_stl(path: &Path) -> PResult<()> {
    use std::io::Write;
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut w = std::io::BufWriter::new(file);
    let (nx, ny) = (1001i64, 500i64);
    w.write_all(&[0u8; 80]).map_err(|e| e.to_string())?;
    let n_tris: u32 = (2 * nx * ny) as u32;
    w.write_all(&n_tris.to_le_bytes()).map_err(|e| e.to_string())?;
    let tri_bytes = |w: &mut std::io::BufWriter<std::fs::File>,
                         tri: &[(f64, f64); 3]|
     -> PResult<()> {
        let mut vals: Vec<f32> = vec![0.0, 0.0, 1.0];
        for (x, y) in tri {
            vals.push(*x as f32);
            vals.push(*y as f32);
            vals.push(0.0);
        }
        for v in vals {
            w.write_all(&v.to_le_bytes()).map_err(|e| e.to_string())?;
        }
        w.write_all(&0u16.to_le_bytes()).map_err(|e| e.to_string())?;
        Ok(())
    };
    for j in 0..ny {
        for i in 0..nx {
            let (x0, x1) = (i as f64 * 0.01, (i + 1) as f64 * 0.01);
            let (y0, y1) = (j as f64 * 0.01, (j + 1) as f64 * 0.01);
            tri_bytes(&mut w, &[(x0, y0), (x1, y0), (x1, y1)])?;
            tri_bytes(&mut w, &[(x0, y0), (x1, y1), (x0, y1)])?;
        }
    }
    w.flush().map_err(|e| e.to_string())?;
    Ok(())
}

fn write_one_tri_stl(path: &Path) -> PResult<()> {
    use std::io::Write;
    let mut w = std::fs::File::create(path).map_err(|e| e.to_string())?;
    w.write_all(&[0u8; 80]).map_err(|e| e.to_string())?;
    w.write_all(&1u32.to_le_bytes()).map_err(|e| e.to_string())?;
    let vals: [f32; 12] = [0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    for v in vals {
        w.write_all(&v.to_le_bytes()).map_err(|e| e.to_string())?;
    }
    w.write_all(&0u16.to_le_bytes()).map_err(|e| e.to_string())?;
    Ok(())
}
