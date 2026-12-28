//! Differential gates vs the Python originals' captured ground
//! truth (KC8 discipline). Requires KC3_GT_DIR (captured outputs)
//! and KC3_FIX_DIR (fixtures) in the environment — the primo seat
//! gate script sets both. Without them the tests skip with a
//! warning, and a green run is NOT a pass.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn dirs() -> Option<(PathBuf, PathBuf)> {
    match (std::env::var("KC3_GT_DIR"), std::env::var("KC3_FIX_DIR")) {
        (Ok(g), Ok(f)) => Some((PathBuf::from(g), PathBuf::from(f))),
        _ => {
            eprintln!("KC3_GT_DIR/KC3_FIX_DIR unset — differential SKIPPED (not a pass)");
            None
        }
    }
}

fn run(bin: &str, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut c = Command::new(bin);
    c.args(args);
    for (k, v) in env {
        c.env(k, v);
    }
    c.output().unwrap()
}

fn stdout(o: &Output) -> String {
    String::from_utf8(o.stdout.clone()).unwrap()
}

fn approx(a: &Value, b: &Value, tol: f64, path: &str) -> Result<(), String> {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            if (x - y).abs() <= tol * (1.0 + x.abs().max(y.abs())) {
                Ok(())
            } else {
                Err(format!("{path}: {x} vs {y} (tol {tol})"))
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            if x.len() != y.len() {
                return Err(format!("{path}: array len {} vs {}", x.len(), y.len()));
            }
            for (i, (u, v)) in x.iter().zip(y).enumerate() {
                approx(u, v, tol, &format!("{path}[{i}]"))?;
            }
            Ok(())
        }
        (Value::Object(x), Value::Object(y)) => {
            if x.len() != y.len() {
                return Err(format!("{path}: object size {} vs {}", x.len(), y.len()));
            }
            for (k, u) in x {
                let v = y
                    .get(k)
                    .ok_or_else(|| format!("{path}.{k}: missing in GT"))?;
                approx(u, v, tol, &format!("{path}.{k}"))?;
            }
            Ok(())
        }
        _ => {
            if a == b {
                Ok(())
            } else {
                Err(format!("{path}: {a} vs {b}"))
            }
        }
    }
}

fn tmpdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("kc3-diff-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn author_clips_byte_exact() {
    let Some((gt, _)) = dirs() else { return };
    let out = tmpdir("author");
    let o = run(
        env!("CARGO_BIN_EXE_author-clips"),
        &[out.to_str().unwrap()],
        &[],
    );
    assert_eq!(o.status.code(), Some(0));
    assert_eq!(
        stdout(&o),
        std::fs::read_to_string(gt.join("author.stdout")).unwrap()
    );
    for f in [
        "solenne_idle.clip.json",
        "solenne_wave.clip.json",
        "solenne_library.manifest.json",
    ] {
        let mine = std::fs::read(out.join(f)).unwrap();
        let want = std::fs::read(gt.join("author").join(f)).unwrap();
        assert_eq!(mine, want, "{f} bytes differ from Python GT");
    }
    // twin-run determinism
    let out2 = tmpdir("author2");
    run(
        env!("CARGO_BIN_EXE_author-clips"),
        &[out2.to_str().unwrap()],
        &[],
    );
    for f in [
        "solenne_idle.clip.json",
        "solenne_wave.clip.json",
        "solenne_library.manifest.json",
    ] {
        assert_eq!(
            std::fs::read(out.join(f)).unwrap(),
            std::fs::read(out2.join(f)).unwrap(),
            "{f} twin-run mismatch"
        );
    }
}

#[test]
fn inject_glb_byte_exact() {
    let Some((gt, fix)) = dirs() else { return };
    let rig = fix.join("rig_a.glb");
    let clips: Vec<String> = ["solenne_idle.clip.json", "solenne_wave.clip.json"]
        .iter()
        .map(|f| gt.join("author").join(f).to_str().unwrap().to_string())
        .collect();
    for (zero, gtname, stdout_name) in [
        (false, "out.glb", "inject.stdout"),
        (true, "out_zero.glb", "inject_zero.stdout"),
    ] {
        let outp = tmpdir(if zero { "injz" } else { "inj" }).join("out.glb");
        let mut args: Vec<&str> = vec![rig.to_str().unwrap(), outp.to_str().unwrap()];
        for c in &clips {
            args.push(c.as_str());
        }
        if zero {
            args.push("--zero");
        }
        let o = run(env!("CARGO_BIN_EXE_inject-glb"), &args, &[]);
        assert_eq!(
            o.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&o.stderr)
        );
        let mine = std::fs::read(&outp).unwrap();
        let want = std::fs::read(gt.join("inject").join(gtname)).unwrap();
        assert_eq!(mine, want, "{gtname} bytes differ from Python GT");
        let want_stdout = std::fs::read_to_string(gt.join(stdout_name))
            .unwrap()
            .replace(
                gt.join("inject").join(gtname).to_str().unwrap(),
                outp.to_str().unwrap(),
            );
        assert_eq!(stdout(&o), want_stdout);
    }
}

#[test]
fn playback_proof_differential() {
    let Some((gt, _)) = dirs() else { return };
    let glb = gt.join("inject").join("out.glb");
    let o = run(
        env!("CARGO_BIN_EXE_playback-proof"),
        &[
            glb.to_str().unwrap(),
            "solenne_idle",
            "0",
            "0.5",
            "1.0",
            "2.0",
        ],
        &[],
    );
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let mine: Value = serde_json::from_str(&stdout(&o)).unwrap();
    let want: Value =
        serde_json::from_str(&std::fs::read_to_string(gt.join("playback.stdout")).unwrap())
            .unwrap();
    approx(&mine, &want, 1e-9, "$").unwrap();
}

#[test]
fn contact_census_differential() {
    let Some((gt, fix)) = dirs() else { return };
    let scene = fix.join("scene.json");
    let rep = tmpdir("census").join("report.json");
    let o = run(
        env!("CARGO_BIN_EXE_contact-census"),
        &[
            scene.to_str().unwrap(),
            "--rig",
            &format!("prima={}", fix.join("rig_a.glb").display()),
            "--rig",
            &format!("wrenna={}", fix.join("rig_b.glb").display()),
            "--json-out",
            rep.to_str().unwrap(),
        ],
        &[],
    );
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert_eq!(
        stdout(&o),
        std::fs::read_to_string(gt.join("census.stdout")).unwrap(),
        "census stdout differs"
    );
    let mine: Value = serde_json::from_str(&std::fs::read_to_string(&rep).unwrap()).unwrap();
    let want: Value =
        serde_json::from_str(&std::fs::read_to_string(gt.join("census_report.json")).unwrap())
            .unwrap();
    approx(&mine, &want, 1e-9, "$").unwrap();
    // refusal path: tampered freeze
    let o = run(
        env!("CARGO_BIN_EXE_contact-census"),
        &[
            fix.join("scene_bad.json").to_str().unwrap(),
            "--rig",
            &format!("prima={}", fix.join("rig_a.glb").display()),
            "--rig",
            &format!("wrenna={}", fix.join("rig_b.glb").display()),
        ],
        &[],
    );
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(
        stdout(&o),
        std::fs::read_to_string(gt.join("census_refuse.stdout")).unwrap()
    );
}

#[test]
fn contact_solve_differential() {
    let Some((gt, fix)) = dirs() else { return };
    let outd = tmpdir("solve");
    let (scene_p, loss_p) = (outd.join("scene.json"), outd.join("loss.json"));
    let o = run(
        env!("CARGO_BIN_EXE_contact-solve"),
        &[scene_p.to_str().unwrap(), loss_p.to_str().unwrap()],
        &[
            (
                "CONTACT_SOLVE_PRIMA_GLB",
                fix.join("rig_a.glb").to_str().unwrap(),
            ),
            (
                "CONTACT_SOLVE_WRENNA_GLB",
                fix.join("rig_b.glb").to_str().unwrap(),
            ),
        ],
    );
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    // stdout: the last line names the (different) output path; the
    // residual lines are compared token-wise at float tolerance.
    let mine_lines: Vec<String> = stdout(&o).lines().map(|s| s.to_string()).collect();
    let want_raw = std::fs::read_to_string(gt.join("solve.stdout")).unwrap();
    let want_lines: Vec<&str> = want_raw.lines().collect();
    assert_eq!(mine_lines.len(), want_lines.len());
    for (m, w) in mine_lines.iter().zip(&want_lines) {
        if w.starts_with("wrote ") {
            assert!(m.starts_with("wrote "), "{m}");
            continue;
        }
        let mt: Vec<&str> = m.split_whitespace().collect();
        let wt: Vec<&str> = w.split_whitespace().collect();
        assert_eq!(mt.len(), wt.len(), "{m} vs {w}");
        for (a, b) in mt.iter().zip(&wt) {
            match (a.parse::<f64>(), b.parse::<f64>()) {
                (Ok(x), Ok(y)) => {
                    assert!(
                        (x - y).abs() <= 1e-9 * (1.0 + x.abs().max(y.abs())),
                        "{a} vs {b}"
                    )
                }
                _ => assert_eq!(a, b),
            }
        }
    }
    for (mine_p, gt_name) in [(&scene_p, "solve_scene.json"), (&loss_p, "solve_loss.json")] {
        let mine: Value = serde_json::from_str(&std::fs::read_to_string(mine_p).unwrap()).unwrap();
        let want: Value =
            serde_json::from_str(&std::fs::read_to_string(gt.join(gt_name)).unwrap()).unwrap();
        approx(&mine, &want, 1e-6, "$").unwrap_or_else(|e| panic!("{gt_name}: {e}"));
    }
}

#[test]
fn manga_panels_differential() {
    let Some((gt, fix)) = dirs() else { return };
    let stub = fix.join("stub_proof.sh");
    let log = tmpdir("manga").join("argv.log");
    let outd = tmpdir("manga").join("out");
    let o = run(
        env!("CARGO_BIN_EXE_generate-panels-native"),
        &[
            fix.join("spec.json").to_str().unwrap(),
            "--out-dir",
            outd.to_str().unwrap(),
            "--proof",
            stub.to_str().unwrap(),
        ],
        &[("MANGA_STUB_LOG", log.to_str().unwrap())],
    );
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    // argv vectors identical to the Python run's, modulo the
    // output-directory prefix each run wrote into --out/--record
    // (the GT run wrote into gt/manga_out, this run into a temp dir)
    let norm_log =
        |s: &str, prefix: &Path| -> String { s.replace(prefix.to_str().unwrap(), "OUTDIR") };
    assert_eq!(
        norm_log(&std::fs::read_to_string(&log).unwrap(), &outd),
        norm_log(
            &std::fs::read_to_string(gt.join("manga_argv.log")).unwrap(),
            &gt.join("manga_out")
        ),
        "proof argv differs"
    );
    // stdout equal modulo the wall-clock field inside the done dicts
    let norm = |s: &str| -> String {
        let mut out = String::new();
        for line in s.lines() {
            if line.contains("gen_wall_s") {
                let mut parts: Vec<&str> = line.split("gen_wall_s': ").collect();
                let head = parts.remove(0);
                let rest = parts.join("gen_wall_s': ");
                let tail = rest.split_once(',').map(|(_, t)| t).unwrap_or("");
                out.push_str(&format!("{head}gen_wall_s': <wall>,{tail}\n"));
            } else {
                out.push_str(line);
                out.push('\n');
            }
        }
        out
    };
    assert_eq!(
        norm(&stdout(&o)),
        norm(&std::fs::read_to_string(gt.join("manga.stdout")).unwrap())
    );
    // gen-log.json: parsed compare, gen_wall_s excluded (timing)
    let mine: Value =
        serde_json::from_str(&std::fs::read_to_string(outd.join("gen-log.json")).unwrap()).unwrap();
    let want: Value = serde_json::from_str(
        &std::fs::read_to_string(gt.join("manga_out").join("gen-log.json")).unwrap(),
    )
    .unwrap();
    let strip = |v: &Value| -> Value {
        let mut v = v.clone();
        for row in v.as_array_mut().unwrap() {
            row.as_object_mut().unwrap().shift_remove("gen_wall_s");
        }
        v
    };
    assert_eq!(strip(&mine), strip(&want));
    // refusal: img2img + ipadapter
    let o = run(
        env!("CARGO_BIN_EXE_generate-panels-native"),
        &[
            fix.join("spec_refuse.json").to_str().unwrap(),
            "--out-dir",
            tmpdir("manga-refuse").to_str().unwrap(),
            "--proof",
            stub.to_str().unwrap(),
        ],
        &[("MANGA_STUB_LOG", log.to_str().unwrap())],
    );
    assert_eq!(o.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&o.stderr).to_string();
    assert!(
        stderr.contains("native_gap: img2img+ipadapter has no torogao-gen path yet (panel px); refusing rather than dropping the identity conditioning"),
        "{stderr}"
    );
    assert_eq!(
        stdout(&o),
        std::fs::read_to_string(gt.join("manga_refuse.stdout")).unwrap()
    );
}

#[test]
fn glbkit_gt_rigs_load() {
    // The synthetic rigs exercise Glb parsing (MAT4 IBM transpose,
    // strided accessors are covered by census/playback above).
    let Some((_, fix)) = dirs() else { return };
    for name in ["rig_a.glb", "rig_b.glb"] {
        let g = torogao_cliplib::glbkit::Glb::load(fix.join(name).to_str().unwrap());
        assert_eq!(g.joints.len(), 13);
        let world = g.fk(None, None);
        let hips = g.joint_world_pos(&world, "mixamorig:Hips");
        assert!((hips[1] - 0.95).abs() < 1e-6, "{hips:?}");
    }
    let _ = Path::new("");
}
