//! P5 harness for torogao-cli (Torogao P5 gate).
//! Rust port of `tests/harness/p5/p5_harness.py`. Check names,
//! order, and verdicts are unchanged.
//!
//! Usage: p5-harness <torogao-cli> <p3-fixtures-dir> <work-dir>
//! Exit code 0 = all checks pass.

use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use torogao_testkit::{
    TOROGAO_EXT, Tally, arr, as_str, ext_of, get, load_json, pyjson, read_inp, save_json_default,
    sha256_file, with_ext, write_inp,
};

fn codes(doc: &Value) -> BTreeSet<String> {
    arr(get(doc, "findings"))
        .iter()
        .map(|f| as_str(get(f, "code")).to_string())
        .collect()
}

/// GLB fixture, mirroring the Python `make_glb` byte layout.
fn make_glb(path: &str) {
    let gltf = json!({
        "asset": {"version": "2.0", "generator": "p5-harness"},
        "nodes": [{"name": "Root"}, {"name": "Head", "mesh": 0}],
        "meshes": [{
            "name": "Face",
            "primitives": [{"attributes": {"POSITION": 0},
                            "targets": [{"POSITION": 1},
                                        {"POSITION": 2}]}],
            "extras": {"targetNames": ["Smile", "EyesClosed"]},
        }],
        "skins": [{"name": "BodySkin", "joints": [0, 1]}],
        "animations": [{"name": "Idle", "channels": [], "samplers": []}],
    });
    let mut json_bytes = pyjson::dumps_default(&gltf).into_bytes();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let total = 12 + 8 + json_bytes.len();
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
    out.extend_from_slice(&json_bytes);
    std::fs::write(path, out).expect("write glb");
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let cli = std::path::Path::new(&args[1])
        .canonicalize()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| args[1].clone());
    let cli = cli.as_str();
    let (p3_fixtures, work) = (&args[2], &args[3]);
    std::fs::create_dir_all(work).expect("workdir");
    let w = |name: &str| format!("{work}/{name}");
    let mut t = Tally::default();

    let identity = format!("{p3_fixtures}/identity-maren.json");
    let hitareas = format!("{p3_fixtures}/hitareas.json");

    // -- base character ----------------------------------------
    let created = w("maren.inx");
    t.run_json(
        cli,
        &[
            "create-character",
            "--identity",
            &identity,
            "--pack",
            "adult",
            "--preset",
            "hair-sway-2step",
            "--out",
            &created,
        ],
        Some(0),
    );
    let maren_ha = w("maren-ha.inx");
    t.run_json(
        cli,
        &[
            "hitareas-author",
            &created,
            "--spec",
            &hitareas,
            "--out",
            &maren_ha,
        ],
        Some(0),
    );

    let inp = read_inp(&created);
    let (payload, tex, sections) = (
        inp.payload.clone(),
        inp.tex_part.clone(),
        inp.sections.clone(),
    );
    let base_ext = ext_of(&sections).expect("ext");

    let mutated = |t_: &str, mutate: &dyn Fn(&mut Value), name: &str| -> String {
        let _ = t_;
        let mut ext = base_ext.clone();
        mutate(&mut ext);
        let path = w(name);
        write_inp(&path, &payload, &tex, &with_ext(&sections, &ext));
        path
    };

    // -- Item 0.5: the surge flips ------------------------------
    println!("== surge F-1: malformed containers are typed ==");
    let raw = std::fs::read(&created).expect("read created");
    let trunc = w("trunc.inx");
    std::fs::write(&trunc, &raw[..raw.len() / 2]).expect("write trunc");
    let (label, path) = ("truncated", trunc.clone());
    let proc = t.run(cli, &["validate", &path], Some(2));
    let doc: Value = serde_json::from_str(&proc.stdout).unwrap_or(Value::Null);
    t.check(
        &format!("F-1 {label}: typed TG-CONTAINER-MALFORMED, clean stderr"),
        as_str(get(&doc, "code")) == "TG-CONTAINER-MALFORMED"
            && !proc.stderr.contains("inochi2d")
            && !proc.stderr.contains(".d:")
            && !proc
                .stdout
                .split("malformed INP container")
                .next()
                .unwrap_or("")
                .contains("core.exception"),
        &format!(
            "doc={doc} stderr={}",
            proc.stderr.chars().take(200).collect::<String>()
        ),
    );
    let empty = w("empty.inx");
    std::fs::write(&empty, b"").expect("write empty");
    let proc = t.run(cli, &["inspect", &empty], Some(2));
    t.check(
        "F-1 empty file: typed unloadable JSON",
        as_str(get(
            &serde_json::from_str::<Value>(&proc.stdout).unwrap_or(Value::Null),
            "code",
        )) == "TG-CONTAINER-MALFORMED",
        "",
    );
    let zeros = w("zeros.inx");
    std::fs::write(&zeros, vec![0u8; 512]).expect("write zeros");
    let proc = t.run(cli, &["validate", &zeros], Some(2));
    t.check(
        "F-1 zero file: typed unloadable JSON",
        as_str(get(
            &serde_json::from_str::<Value>(&proc.stdout).unwrap_or(Value::Null),
            "code",
        )) == "TG-CONTAINER-MALFORMED",
        "",
    );

    println!("== surge F-3: the output guard ==");
    let proc = t.run(
        cli,
        &[
            "create-character",
            "--identity",
            &identity,
            "--pack",
            "adult",
            "--out",
            &created,
        ],
        Some(1),
    );
    let doc: Value = serde_json::from_str(&proc.stdout).unwrap_or(Value::Null);
    t.check(
        "F-3 existing output refuses TG-OUT-EXISTS",
        as_str(get(&doc, "code")) == "TG-OUT-EXISTS",
        &format!("doc={doc}"),
    );
    let proc = t.run(
        cli,
        &[
            "hitareas-author",
            &created,
            "--spec",
            &hitareas,
            "--out",
            &created,
        ],
        Some(1),
    );
    let doc: Value = serde_json::from_str(&proc.stdout).unwrap_or(Value::Null);
    t.check(
        "F-3 output == input refuses TG-OUT-IS-INPUT (D01)",
        as_str(get(&doc, "code")) == "TG-OUT-IS-INPUT",
        &format!("doc={doc}"),
    );
    let proc = t.run(
        cli,
        &[
            "create-character",
            "--identity",
            &identity,
            "--pack",
            "adult",
            "--out",
            &identity,
        ],
        Some(1),
    );
    t.check(
        "F-3 create over its own identity refuses TG-OUT-IS-INPUT",
        as_str(get(
            &serde_json::from_str::<Value>(&proc.stdout).unwrap_or(Value::Null),
            "code",
        )) == "TG-OUT-IS-INPUT",
        "",
    );
    t.run_json(
        cli,
        &[
            "create-character",
            "--identity",
            &identity,
            "--pack",
            "adult",
            "--out",
            &created,
            "--force",
        ],
        Some(0),
    );
    let export_dir = w("export1");
    t.run_json(
        cli,
        &["export-rig", &created, "--out", &export_dir],
        Some(0),
    );
    let proc = t.run(
        cli,
        &["export-rig", &created, "--out", &export_dir],
        Some(4),
    );
    t.check(
        "F-3 export-rig re-export refuses TG-OUT-EXISTS at rc 4",
        as_str(get(
            &serde_json::from_str::<Value>(&proc.stdout).unwrap_or(Value::Null),
            "code",
        )) == "TG-OUT-EXISTS",
        "",
    );
    t.run_json(
        cli,
        &["export-rig", &created, "--out", &export_dir, "--force"],
        Some(0),
    );

    println!("== surge F-2: one rating verdict ==");
    let stamp_case = |name: &str, meta: Value| -> String {
        mutated(
            "",
            &|ext: &mut Value| {
                ext["meta"] = meta.clone();
            },
            name,
        )
    };
    let a12 = stamp_case(
        "a12.inx",
        json!({
            "pack": "adult", "lane": "all-ages", "rating": "all-ages",
            "basis": "surge A12: lane field disagrees with the pack"}),
    );
    let proc = t.run(cli, &["rating-check", &a12], Some(1));
    let doc: Value = serde_json::from_str(&proc.stdout).unwrap_or(Value::Null);
    t.check(
        "F-2/A12 stamp lane != pack lane refuses (TG-RATING-LANE-MISMATCH)",
        as_str(get(&doc, "result")) == "mismatch"
            && as_str(get(&doc, "code")) == "TG-RATING-LANE-MISMATCH",
        &format!("doc={doc}"),
    );
    let val = t.run_json(cli, &["validate", &a12], Some(1));
    t.check(
        "F-2/A12 validate agrees with rating-check",
        codes(&val).contains("TG-RATING-LANE-MISMATCH"),
        "",
    );
    let nostamp = mutated(
        "",
        &|ext: &mut Value| {
            ext.as_object_mut().expect("ext").remove("meta");
        },
        "nostamp.inx",
    );
    let proc = t.run(cli, &["rating-check", &nostamp], Some(1));
    let doc: Value = serde_json::from_str(&proc.stdout).unwrap_or(Value::Null);
    t.check(
        "F-2/B03 unstamped project: rating-check 'missing' rc 1",
        as_str(get(&doc, "result")) == "missing"
            && as_str(get(&doc, "code")) == "TG-RATING-STAMP-MISSING",
        &format!("doc={doc}"),
    );
    let val = t.run_json(cli, &["validate", &nostamp], Some(1));
    t.check(
        "F-2/B03 validate agrees (TG-RATING-STAMP-MISSING)",
        codes(&val).contains("TG-RATING-STAMP-MISSING"),
        "",
    );
    let badext = w("badext.inx");
    let mut bad_sections: Vec<(String, Vec<u8>)> =
        vec![(TOROGAO_EXT.to_string(), b"{not json".to_vec())];
    for (n, b) in &sections {
        if n != TOROGAO_EXT {
            bad_sections.push((n.clone(), b.clone()));
        }
    }
    write_inp(&badext, &payload, &tex, &bad_sections);
    let proc = t.run(cli, &["rating-check", &badext], Some(1));
    let doc: Value = serde_json::from_str(&proc.stdout).unwrap_or(Value::Null);
    t.check(
        "F-2/B04 malformed EXT: rating-check 'malformed' TG-EXT-MALFORMED",
        as_str(get(&doc, "result")) == "malformed"
            && as_str(get(&doc, "code")) == "TG-EXT-MALFORMED",
        &format!("doc={doc}"),
    );

    println!("== surge F-4/F-5/F-6: container + section discipline ==");
    let dup = w("dup-ext.inx");
    let mut dup_sections = sections.clone();
    dup_sections.push((
        TOROGAO_EXT.to_string(),
        pyjson::dumps_default(&base_ext).into_bytes(),
    ));
    write_inp(&dup, &payload, &tex, &dup_sections);
    let val = t.run_json(cli, &["validate", &dup], Some(1));
    t.check(
        "F-4/A09 duplicate Torogao EXT section -> TG-EXT-DUPLICATE",
        codes(&val).contains("TG-EXT-DUPLICATE"),
        &format!("codes={:?}", codes(&val)),
    );
    let trailing = w("trailing.inx");
    let mut raw2 = raw.clone();
    raw2.extend_from_slice(b"GARBAGE!");
    std::fs::write(&trailing, &raw2).expect("write trailing");
    let val = t.run_json(cli, &["validate", &trailing], None);
    t.check(
        "F-4/A10 trailing bytes -> TG-CONTAINER-TRAILING",
        codes(&val).contains("TG-CONTAINER-TRAILING")
            || as_str(get(&val, "code")) == "TG-CONTAINER-MALFORMED",
        &format!(
            "doc={}",
            pyjson::dumps_default(&val)
                .chars()
                .take(200)
                .collect::<String>()
        ),
    );
    let wrong = w("wrongtype.inx");
    let mut wrong_sections: Vec<(String, Vec<u8>)> =
        vec![(TOROGAO_EXT.to_string(), b"\"just a string\"".to_vec())];
    for (n, b) in &sections {
        if n != TOROGAO_EXT {
            wrong_sections.push((n.clone(), b.clone()));
        }
    }
    write_inp(&wrong, &payload, &tex, &wrong_sections);
    let val = t.run_json(cli, &["validate", &wrong], Some(1));
    t.check(
        "F-5/A08+D03 EXT section of wrong type -> TG-EXT-TYPE",
        codes(&val).contains("TG-EXT-TYPE"),
        &format!("codes={:?}", codes(&val)),
    );
    let dupstate = mutated(
        "",
        &|ext: &mut Value| {
            let first = ext["states"][0].clone();
            ext["states"].as_array_mut().expect("states").push(first);
        },
        "dupstate.inx",
    );
    let val = t.run_json(cli, &["validate", &dupstate], Some(1));
    t.check(
        "F-6/A11+C03 duplicate state name -> TG-STATE-DUPLICATE",
        codes(&val).contains("TG-STATE-DUPLICATE"),
        &format!("codes={:?}", codes(&val)),
    );
    let track1 = w("track-1s.json");
    save_json_default(
        &track1,
        &json!({"format": "torogao-input-track/1", "fps": 60, "steps": 60, "inputs": {}}),
    );
    let proc = t.run(
        cli,
        &[
            "apply-state",
            &dupstate,
            "--track",
            &track1,
            "--state",
            "neutral",
            "--out",
            &w("dup-curves.json"),
        ],
        Some(3),
    );
    t.check(
        "F-6 apply-state refuses the ambiguous name",
        proc.stdout.contains("TG-STATE-DUPLICATE"),
        &proc.stdout.chars().take(200).collect::<String>(),
    );

    println!("== surge F-8: field-named errors, right nouns ==");
    let badhit = mutated(
        "",
        &|ext: &mut Value| {
            ext["consumer"]["hitAreas"] = json!([{
            "name": "bad", "binding": {"part": "Head"},
            "shape": {"kind": "rect", "x": 0, "y": 0, "w": -5, "h": 10}}]);
        },
        "badhit.inx",
    );
    let val = t.run_json(cli, &["validate", &badhit], Some(1));
    let msgs: String = arr(get(&val, "findings"))
        .iter()
        .map(|f| as_str(get(f, "message")))
        .collect::<Vec<_>>()
        .join(" ");
    t.check(
        "F-8/D02 negative width names the field and the value",
        codes(&val).contains("TG-HITAREA-SHAPE") && msgs.contains("'w'") && msgs.contains("-5"),
        &format!("msgs={}", msgs.chars().take(200).collect::<String>()),
    );
    let proc = t.run(
        cli,
        &[
            "instantiate-template",
            "base-humanoid",
            "--preset",
            "nope-preset",
            "--out",
            &w("x.inx"),
        ],
        None,
    );
    t.check(
        "F-8/G05 unknown preset is called a preset",
        proc.stdout.contains("preset 'nope-preset' not found"),
        &format!(
            "stdout={}",
            proc.stdout.chars().take(200).collect::<String>()
        ),
    );
    let proc = t.run(
        cli,
        &[
            "instantiate-template",
            "base-humanoid",
            "--preset",
            "base-humanoid",
            "--out",
            &w("x.inx"),
        ],
        None,
    );
    t.check(
        "F-8 wrong-kind preset names the kind problem",
        proc.stdout.contains("is not a physics-chain preset"),
        &format!(
            "stdout={}",
            proc.stdout.chars().take(200).collect::<String>()
        ),
    );

    println!("== surge F-7: CLI parity ==");
    let info = t.run_json(cli, &["project-info", &created], Some(0));
    t.check(
        "F-7 project-info answers on the CLI",
        as_str(get(&info, "container")) == "INP" && get(&info, "payload") == &json!(true),
        "",
    );
    let track = w("track.json");
    save_json_default(
        &track,
        &json!({"format": "torogao-input-track/1", "fps": 60, "steps": 30, "inputs": {}}),
    );
    let curves = w("apply-state-curves.json");
    let doc = t.run_json(
        cli,
        &[
            "apply-state",
            &created,
            "--track",
            &track,
            "--state",
            "bliss",
            "--out",
            &curves,
        ],
        Some(0),
    );
    t.check(
        "F-7 apply-state composes on the CLI",
        get(&doc, "series").as_f64().unwrap_or(0.0) > 0.0
            && std::path::Path::new(&curves).is_file(),
        "",
    );

    // -- Item 5: paths -------------------------------------------
    println!("== paths (Addition S) ==");
    let env: Vec<(String, String)> = vec![
        ("TOROGAO_DATA_PATH".to_string(), w("forced-data")),
        ("TOROGAO_CONFIG_PATH".to_string(), w("forced-config")),
        ("TOROGAO_STATE_PATH".to_string(), w("forced-state")),
        ("TOROGAO_CACHE_PATH".to_string(), w("forced-cache")),
    ];
    let doc = t.run_json_env(cli, &["paths"], Some(0), &env);
    t.check(
        "forced-path overrides win on every kind",
        as_str(get(&doc, "data")) == w("forced-data")
            && as_str(get(&doc, "config")) == w("forced-config")
            && as_str(get(&doc, "state")) == w("forced-state")
            && as_str(get(&doc, "cache")) == w("forced-cache"),
        &format!("doc={doc}"),
    );
    t.check(
        "playroom defaults ride the data dir",
        as_str(get(&doc, "playroomSets")).ends_with(
            &std::path::Path::new("playroom")
                .join("sets")
                .to_string_lossy()
                .into_owned(),
        ),
        "",
    );

    // -- Item 1: scenes -------------------------------------------
    println!("== scenes ==");
    let doc = t.run_json(cli, &["scene-info", "conditioning-lab"], Some(0));
    t.check(
        "conditioning lab census",
        get(&doc, "fluidEmitters") == &json!(1)
            && get(&doc, "fixtures") == &json!(2)
            && get(&doc, "props") == &json!(2),
        &format!("doc={doc}"),
    );
    let doc = t.run_json(
        cli,
        &[
            "scene-validate",
            "conditioning-lab",
            "--project",
            &created,
            "--pack",
            "adult",
        ],
        Some(0),
    );
    t.check(
        "conditioning lab validates grounded",
        as_str(get(&doc, "result")) == "valid",
        &format!(
            "doc={}",
            pyjson::dumps_default(&doc)
                .chars()
                .take(300)
                .collect::<String>()
        ),
    );
    let cli_dir = std::path::Path::new(cli)
        .parent()
        .expect("cli dir")
        .to_path_buf();
    let cand1 = cli_dir
        .join("..")
        .join("..")
        .join("..")
        .join("scenes")
        .join("conditioning-lab.json");
    let repo_scene = if cand1.exists() {
        cand1.to_string_lossy().into_owned()
    } else {
        "scenes/conditioning-lab.json".to_string()
    };
    let scene = load_json(&repo_scene);
    let mut bad_anchor = scene.clone();
    bad_anchor["fixtures"][0]["anchors"][0]["part"] = json!("NoSuchPart");
    let p = w("scene-bad-anchor.json");
    save_json_default(&p, &bad_anchor);
    let doc = t.run_json(
        cli,
        &[
            "scene-validate",
            &p,
            "--project",
            &created,
            "--pack",
            "adult",
        ],
        Some(1),
    );
    t.check(
        "unknown anchor part -> TG-SCENE-UNKNOWN-PART",
        codes(&doc).contains("TG-SCENE-UNKNOWN-PART"),
        &format!("codes={:?}", codes(&doc)),
    );
    let mut bad_consent = scene.clone();
    bad_consent["characters"][0]["consent"]["adult"] = json!(false);
    let p = w("scene-bad-consent.json");
    save_json_default(&p, &bad_consent);
    let doc = t.run_json(
        cli,
        &[
            "scene-validate",
            &p,
            "--project",
            &created,
            "--pack",
            "adult",
        ],
        Some(1),
    );
    t.check(
        "consent record failing the pack model -> TG-SCENE-CONSENT",
        codes(&doc).contains("TG-SCENE-CONSENT"),
        &format!("codes={:?}", codes(&doc)),
    );

    println!("== fluids ==");
    let fluid_out = w("fluid.json");
    t.run_json(
        cli,
        &[
            "fluid-sim",
            "conditioning-lab",
            "--project",
            &maren_ha,
            "--seconds",
            "4",
            "--out",
            &fluid_out,
        ],
        Some(0),
    );
    let runs = load_json(&fluid_out)["runs"].clone();
    let run0 = arr(&runs).first().cloned().unwrap_or(Value::Null);
    t.check(
        "milk run lands and touches the face as 'trance'",
        arr(&runs).len() == 1
            && !arr(get(&run0, "landings")).is_empty()
            && !arr(get(&run0, "faceContacts")).is_empty()
            && as_str(get(&arr(get(&run0, "faceContacts"))[0], "expression")) == "trance",
        &format!(
            "runs={}",
            pyjson::dumps_default(&runs)
                .chars()
                .take(200)
                .collect::<String>()
        ),
    );
    let mut shas = BTreeSet::new();
    for i in 0..3 {
        let o = w(&format!("fluid-det-{i}.json"));
        t.run_json(
            cli,
            &[
                "fluid-sim",
                "conditioning-lab",
                "--project",
                &maren_ha,
                "--seconds",
                "4",
                "--out",
                &o,
            ],
            Some(0),
        );
        shas.insert(sha256_file(&o));
    }
    t.check("fluid record byte-identical x3", shas.len() == 1, "");

    // -- Item 8: effects -------------------------------------------
    println!("== effects ==");
    let fxdoc_path = w("fx.json");
    save_json_default(&fxdoc_path, get(&scene, "effects"));
    let doc = t.run_json(
        cli,
        &["effects-validate", &fxdoc_path, "--project", &created],
        Some(0),
    );
    t.check(
        "the lab's stack validates against the project",
        as_str(get(&doc, "result")) == "valid",
        &format!(
            "doc={}",
            pyjson::dumps_default(&doc)
                .chars()
                .take(200)
                .collect::<String>()
        ),
    );
    let manifest = w("fx-manifest.json");
    t.run_json(
        cli,
        &[
            "effects-compile",
            &fxdoc_path,
            "--project",
            &created,
            "--out",
            &manifest,
        ],
        Some(0),
    );
    let man = load_json(&manifest);
    let dash = arr(get(&man, "effects"))
        .iter()
        .find(|e| as_str(get(e, "kind")) == "dashboard")
        .expect("dashboard effect")
        .clone();
    t.check(
        "compile resolves dashboard bindings to live parameters",
        arr(get(&dash, "bindings"))
            .iter()
            .all(|b| get(b, "resolved") == &json!(true)),
        "",
    );
    let mut badfx = get(&scene, "effects").clone();
    badfx["effects"][1]["bindings"][0]["parameter"] = json!("ParamNope");
    let p = w("fx-bad.json");
    save_json_default(&p, &badfx);
    let doc = t.run_json(
        cli,
        &["effects-validate", &p, "--project", &created],
        Some(1),
    );
    t.check(
        "unknown dashboard parameter -> TG-FX-BINDING",
        codes(&doc).contains("TG-FX-BINDING"),
        &format!("codes={:?}", codes(&doc)),
    );

    // -- Item 7: controllers + override ------------------------------
    println!("== controllers + override ==");
    let ctrl = w("ctrl.json");
    save_json_default(
        &ctrl,
        &json!({"format": "torogao-controller-values/1", "values": {"trance-depth": 1}}),
    );
    let out = w("ctrl-curves.json");
    t.run_json(
        cli,
        &[
            "physics-preview",
            &created,
            "--track",
            &track,
            "--controllers",
            &ctrl,
            "--out",
            &out,
        ],
        Some(0),
    );
    let out_doc = load_json(&out);
    let eye_series = arr(get(&out_doc, "series"))
        .iter()
        .find(|s| as_str(get(s, "parameter")) == "ParamEyeLOpen")
        .expect("eye series")
        .clone();
    let eye0 = arr(get(&eye_series, "values"))
        .first()
        .and_then(|v| v.as_f64())
        .unwrap_or(f64::NAN);
    t.check(
        "controller fans out (eyes close toward trance)",
        (eye0 - 0.15).abs() < 1e-4,
        &format!("eye={eye0}"),
    );
    let badctrl_ext = mutated(
        "",
        &|ext: &mut Value| {
            ext.as_object_mut().expect("ext").insert(
                "controllers".into(),
                json!([{"id": "x", "label": "X", "min": 0, "max": 1, "default": 0,
                    "bindings": [{"parameter": "ParamNope", "gain": 1, "offset": 0}]}]),
            );
        },
        "badctrl.inx",
    );
    let val = t.run_json(cli, &["validate", &badctrl_ext], Some(1));
    t.check(
        "controller binding an unknown parameter refuses validation",
        codes(&val).contains("TG-CONTROLLER-UNKNOWN-PARAM"),
        &format!("codes={:?}", codes(&val)),
    );
    let badvalues = w("ctrl-bad.json");
    save_json_default(
        &badvalues,
        &json!({"format": "torogao-controller-values/1", "values": {"nope": 1}}),
    );
    let proc = t.run(
        cli,
        &[
            "physics-preview",
            &created,
            "--track",
            &track,
            "--controllers",
            &badvalues,
            "--out",
            &w("z.json"),
        ],
        Some(3),
    );
    t.check(
        "values naming an unknown controller refuse",
        proc.stderr.contains("unknown controller"),
        &format!(
            "stderr={}",
            proc.stderr.chars().take(150).collect::<String>()
        ),
    );

    // -- Item 6: tracking ----------------------------------------------
    println!("== tracking ==");
    let targets = w("targets.json");
    save_json_default(
        &targets,
        &json!({"targets": [{"time": 0, "x": 0, "y": 0},
                            {"time": 2, "x": 20, "y": -10},
                            {"time": 4, "x": -15, "y": 5}]}),
    );
    let gaze = w("gaze-take.json");
    t.run_json(
        cli,
        &[
            "gaze-take",
            "--targets",
            &targets,
            "--seed",
            "7",
            "--seconds",
            "4",
            "--out",
            &gaze,
        ],
        Some(0),
    );
    let doc = t.run_json(
        cli,
        &["tracking-validate", &gaze, "--pack", "adult"],
        Some(0),
    );
    t.check(
        "generated gaze take validates against its set",
        as_str(get(&doc, "result")) == "valid",
        &format!(
            "doc={}",
            pyjson::dumps_default(&doc)
                .chars()
                .take(200)
                .collect::<String>()
        ),
    );
    let baked = w("gaze-curves.json");
    t.run_json(
        cli,
        &[
            "tracking-bake",
            &gaze,
            "--pack",
            "adult",
            "--seconds",
            "1",
            "--out",
            &baked,
        ],
        Some(0),
    );
    let bdoc = load_json(&baked);
    t.check(
        "bake emits the two gaze series at the step grid",
        arr(get(&bdoc, "series")).len() == 2 && get(&bdoc, "steps") == &json!(60),
        &format!(
            "doc={}",
            pyjson::dumps_default(&bdoc)
                .chars()
                .take(150)
                .collect::<String>()
        ),
    );
    let mut bad_take = json!({"format": "torogao-tracking-take/1", "source": "x",
                "set": "face-standard", "fps": 60,
                "frames": [{"time": 0, "values": {"ParamNope": 1}}]});
    let p = w("take-bad.json");
    save_json_default(&p, &bad_take);
    let doc = t.run_json(cli, &["tracking-validate", &p, "--pack", "adult"], Some(1));
    t.check(
        "unknown tracking ID -> TG-TRACK-UNKNOWN-ID",
        codes(&doc).contains("TG-TRACK-UNKNOWN-ID"),
        &format!("codes={:?}", codes(&doc)),
    );
    bad_take["frames"][0]["values"] = json!({"ParamAngleX": 45});
    save_json_default(&p, &bad_take);
    let doc = t.run_json(cli, &["tracking-validate", &p, "--pack", "adult"], Some(1));
    t.check(
        "out-of-range value -> TG-TRACK-RANGE",
        codes(&doc).contains("TG-TRACK-RANGE"),
        &format!("codes={:?}", codes(&doc)),
    );
    let empty_track = w("empty-track.json");
    save_json_default(
        &empty_track,
        &json!({"format": "torogao-input-track/1", "fps": 60, "steps": 60, "inputs": {}}),
    );
    let out = w("override-curves.json");
    t.run_json(
        cli,
        &[
            "physics-preview",
            &created,
            "--track",
            &empty_track,
            "--override",
            &baked,
            "--out",
            &out,
        ],
        Some(0),
    );
    let oseries: BTreeSet<String> = arr(get(&load_json(&out), "series"))
        .iter()
        .map(|s| as_str(get(s, "parameter")).to_string())
        .collect();
    t.check(
        "override take composes into the preview",
        oseries.contains("ParamAngleX"),
        "",
    );
    let rich_track = w("rich-track.json");
    save_json_default(
        &rich_track,
        &json!({"format": "torogao-input-track/1", "fps": 60, "steps": 60,
                "inputs": {"ParamAngleX": vec![0.0; 60]}}),
    );
    let proc = t.run(
        cli,
        &[
            "physics-preview",
            &created,
            "--track",
            &rich_track,
            "--override",
            &baked,
            "--out",
            &w("z2.json"),
        ],
        None,
    );
    t.check(
        "track + take on one parameter refuses (two authored layers)",
        proc.rc != 0 && (proc.stdout.clone() + &proc.stderr).contains("both drive parameter"),
        &format!(
            "rc={} out={}",
            proc.rc,
            proc.stdout.chars().take(150).collect::<String>()
        ),
    );

    // -- Items 2/3: Playroom + prefsets ----------------------------------
    println!("== playroom ==");
    let session = w("session.json");
    let doc = t.run_json(
        cli,
        &[
            "playroom-create",
            "--identity",
            &identity,
            "--pack",
            "adult",
            "--out",
            &w("pr-character.inx"),
            "--session",
            &session,
            "--scene",
            "conditioning-lab",
            "--activity",
            "conditioning",
        ],
        Some(0),
    );
    t.check(
        "playroom-create makes character + session in one call",
        as_str(get(&doc, "result")) == "created" && std::path::Path::new(&session).is_file(),
        "",
    );
    t.run_json(
        cli,
        &[
            "playroom-set",
            &session,
            "--field",
            "vocalMode",
            "--value",
            "dirty-talk",
        ],
        Some(0),
    );
    let sdoc = load_json(&session);
    t.check(
        "playroom-set updates the vocal lane",
        as_str(get(get(&sdoc, "vocalLane"), "mode")) == "dirty-talk",
        "",
    );
    let proc = t.run(
        cli,
        &[
            "playroom-set",
            &session,
            "--field",
            "nonsense",
            "--value",
            "x",
        ],
        Some(1),
    );
    t.check("playroom-set refuses an unknown field", proc.rc == 1, "");
    t.run_json(
        cli,
        &[
            "playroom-open",
            "--character",
            &maren_ha,
            "--pack",
            "adult",
            "--scene",
            "conditioning-lab",
            "--activity",
            "conditioning",
            "--session",
            &session,
            "--force",
        ],
        Some(0),
    );
    let snap = w("snapshot.json");
    let doc = t.run_json(
        cli,
        &["playroom-compose", &session, "--out", &snap],
        Some(0),
    );
    t.check(
        "compose fires the fluid face-contact expression (trance)",
        arr(get(&doc, "expressionsFired"))
            .iter()
            .any(|e| as_str(e) == "trance"),
        &format!("fired={:?}", get(&doc, "expressionsFired")),
    );
    let sets_dir = w("sets");
    let good_set = json!({"format": "torogao-preference-set/1", "name": "lab-kit",
                "wardrobe": [{"article": "trance-visor", "state": "worn"}],
                "morphs": {}, "appearance": {}});
    let set_file = w("lab-kit.json");
    save_json_default(&set_file, &good_set);
    t.run_json(
        cli,
        &[
            "prefset-save",
            "--name",
            "lab-kit",
            "--dir",
            &sets_dir,
            "--set",
            &set_file,
        ],
        Some(0),
    );
    let doc = t.run_json(cli, &["prefset-list", "--dir", &sets_dir], Some(0));
    t.check(
        "prefset round-trips through the sets dir",
        get(&doc, "sets") == &json!(["lab-kit"]),
        &format!("doc={doc}"),
    );
    t.run_json(
        cli,
        &[
            "prefset-apply",
            &session,
            "--set",
            "lab-kit",
            "--dir",
            &sets_dir,
        ],
        Some(0),
    );
    let sdoc = load_json(&session);
    t.check(
        "applying the set lands the wardrobe on the session",
        get(&sdoc, "wardrobe") == get(&good_set, "wardrobe"),
        "",
    );
    let bad_set = json!({"format": "torogao-preference-set/1", "name": "bad",
               "wardrobe": [{"article": "jetpack", "state": "worn"}]});
    save_json_default(&w("bad.json"), &bad_set);
    t.run_json(
        cli,
        &[
            "prefset-save",
            "--name",
            "bad",
            "--dir",
            &sets_dir,
            "--set",
            &w("bad.json"),
        ],
        Some(0),
    );
    let proc = t.run(
        cli,
        &[
            "prefset-apply",
            &session,
            "--set",
            "bad",
            "--dir",
            &sets_dir,
        ],
        Some(1),
    );
    t.check(
        "unknown wardrobe article refuses TG-WARDROBE-UNKNOWN-ARTICLE",
        proc.stdout.contains("TG-WARDROBE-UNKNOWN-ARTICLE"),
        &format!(
            "stdout={}",
            proc.stdout.chars().take(200).collect::<String>()
        ),
    );

    // -- Item 9: GLB -------------------------------------------------------
    println!("== glb ==");
    let glb = w("maren.glb");
    make_glb(&glb);
    let doc = t.run_json(cli, &["glb-info", &glb], Some(0));
    t.check(
        "GLB census reads morphs, skins, animations",
        get(&doc, "morphTargets") == &json!(["Smile", "EyesClosed"])
            && get(&doc, "animations") == &json!(1)
            && get(&doc, "skins") == &json!(["BodySkin"]),
        &format!("doc={doc}"),
    );
    let governed = [
        "neutral",
        "smile",
        "joy",
        "playful",
        "longing",
        "desire",
        "arousal",
        "trance",
        "overwhelmed",
        "bliss",
    ];
    let mut expressions = Map::new();
    for name in governed {
        expressions.insert(
            name.to_string(),
            json!({"morphs": {"Smile": 0.5, "EyesClosed": 0.25}}),
        );
    }
    let mut expr_map = json!({"format": "torogao-expression-map-3d/1",
                "character": "Maren", "glb": "maren.glb",
                "expressions": Value::Object(expressions)});
    let map_path = w("expr-map.json");
    save_json_default(&map_path, &expr_map);
    let doc = t.run_json(
        cli,
        &[
            "glb-expression-check",
            &map_path,
            "--glb",
            &glb,
            "--pack",
            "adult",
        ],
        Some(0),
    );
    t.check(
        "every governed expression resolves in 3D",
        as_str(get(&doc, "result")) == "complete",
        &format!("doc={doc}"),
    );
    expr_map["expressions"]
        .as_object_mut()
        .expect("expressions")
        .remove("bliss");
    save_json_default(&map_path, &expr_map);
    let doc = t.run_json(
        cli,
        &[
            "glb-expression-check",
            &map_path,
            "--glb",
            &glb,
            "--pack",
            "adult",
        ],
        Some(1),
    );
    t.check(
        "a missing governed expression -> TG-EXPR-MISSING",
        arr(get(&doc, "problems"))
            .iter()
            .any(|p| as_str(p).contains("TG-EXPR-MISSING")),
        &format!("doc={doc}"),
    );
    let doc = t.run_json(
        cli,
        &["glb-resolve-expression", &map_path, "--name", "trance"],
        Some(0),
    );
    t.check(
        "resolve returns the morph weights",
        get(get(&doc, "morphs"), "Smile") == &json!(0.5),
        "",
    );

    // -- Item 10: video ------------------------------------------------------
    println!("== video ==");
    let clips = w("clips.json");
    save_json_default(
        &clips,
        &json!({"tempo": {"bpm": 120},
               "clips": [{"id": "intro", "source": "a.mp4", "in": 0, "out": 2},
                         {"id": "main", "source": "b.mp4", "in": 1, "out": 5}]}),
    );
    let timeline = w("timeline.json");
    let doc = t.run_json(cli, &["video-build", &clips, "--out", &timeline], Some(0));
    t.check(
        "video-build sequences clips back-to-back (6 s)",
        // Python: doc["duration"] == 6, where 6.0 == 6 is true;
        // compare numerically, not by JSON number type.
        get(&doc, "duration").as_f64() == Some(6.0),
        &format!("doc={doc}"),
    );
    let doc = t.run_json(cli, &["video-validate", &timeline], Some(0));
    t.check(
        "built timeline validates",
        as_str(get(&doc, "result")) == "valid",
        "",
    );
    let doc = t.run_json(cli, &["video-tempo", &timeline], Some(0));
    t.check(
        "tempo report: every boundary on the 120 bpm grid",
        get(&doc, "onBeat") == get(&doc, "total") && get(&doc, "total") == &json!(4),
        &format!("doc={doc}"),
    );
    let mut overlap = load_json(&timeline);
    overlap["tracks"][0]["clips"][1]["start"] = json!(1);
    let p = w("timeline-overlap.json");
    save_json_default(&p, &overlap);
    let doc = t.run_json(cli, &["video-validate", &p], Some(1));
    t.check(
        "overlapping clips on one track -> TG-VIDEO-OVERLAP",
        codes(&doc).contains("TG-VIDEO-OVERLAP"),
        &format!("codes={:?}", codes(&doc)),
    );
    let edl_dir = w("edl");
    t.run_json(
        cli,
        &["video-export", &timeline, "--out", &edl_dir],
        Some(0),
    );
    t.check(
        "export writes the three edit-decision artifacts",
        ["concat.txt", "edl.json", "chapters.txt"]
            .iter()
            .all(|n| std::path::Path::new(&format!("{edl_dir}/{n}")).is_file()),
        "",
    );

    // -- Item 11: Scenes track -------------------------------------------
    println!("== scenes track ==");
    let listing = t.run_json(
        cli,
        &["tutorial-list", "adult", "--track", "scenes"],
        Some(0),
    );
    t.check(
        "adult Scenes track lists 6 lessons",
        as_str(get(&listing, "track")) == "scenes" && arr(get(&listing, "lessons")).len() == 6,
        "",
    );
    let progress = w("scenes-progress.json");
    for lesson in [
        "scenes-meet-the-lab",
        "scenes-room-that-breathes",
        "scenes-machines-and-rigs",
        "scenes-the-visor",
        "scenes-fluids",
        "scenes-capstone",
    ] {
        let doc = t.run_json(
            cli,
            &[
                "tutorial-check",
                "adult",
                lesson,
                &created,
                "--track",
                "scenes",
                "--progress",
                &progress,
            ],
            Some(0),
        );
        t.check(
            &format!("scenes lesson {lesson} passes"),
            get(&doc, "passed") == &json!(true),
            &format!(
                "doc={}",
                pyjson::dumps_default(&doc)
                    .chars()
                    .take(200)
                    .collect::<String>()
            ),
        );
    }
    let status = t.run_json(
        cli,
        &[
            "tutorial-status",
            "--pack",
            "adult",
            "--track",
            "scenes",
            "--progress",
            &progress,
        ],
        Some(0),
    );
    t.check(
        "Scenes track totals 110 XP",
        get(&status, "xpTotal") == &json!(110),
        &format!("status={status}"),
    );

    // -- registry + MCP -----------------------------------------------------
    println!("== registry ==");
    let dump = t.run_json(cli, &["registry-dump"], Some(0));
    let names: BTreeSet<String> = arr(get(&dump, "tools"))
        .iter()
        .map(|x| as_str(get(x, "name")).to_string())
        .collect();
    let p5_tools: BTreeSet<&str> = [
        "scene-info",
        "scene-validate",
        "fluid-sim",
        "playroom-open",
        "playroom-set",
        "playroom-compose",
        "playroom-create",
        "prefset-list",
        "prefset-save",
        "prefset-apply",
        "tracking-validate",
        "tracking-bake",
        "effects-validate",
        "effects-compile",
        "glb-info",
        "glb-expression-check",
        "glb-resolve-expression",
        "video-validate",
        "video-build",
        "video-export",
        "video-tempo",
    ]
    .into_iter()
    .collect();
    t.check(
        "registry v5.0.0 carries 76 tools incl. the 21 P5 tools",
        as_str(get(&dump, "version")) == "5.0.0"
            && names.len() == 76
            && p5_tools.iter().all(|n| names.contains(*n)),
        &format!(
            "version={} count={}",
            as_str(get(&dump, "version")),
            names.len()
        ),
    );
    let mut proc = Command::new(cli)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn mcp");
    let mut stdin = proc.stdin.take().expect("stdin");
    let mut stdout = BufReader::new(proc.stdout.take().expect("stdout"));
    macro_rules! send {
        ($v:expr) => {{
            stdin
                .write_all(pyjson::dumps_default(&$v).as_bytes())
                .expect("send");
            stdin.write_all(b"\n").expect("send nl");
            stdin.flush().expect("flush");
        }};
    }
    macro_rules! recv {
        () => {{
            let mut line = String::new();
            stdout.read_line(&mut line).expect("recv");
            serde_json::from_str::<Value>(line.trim_end()).expect("recv json")
        }};
    }
    send!(
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2024-11-05", "capabilities": {},
        "clientInfo": {"name": "p5-harness", "version": "1.0"}}})
    );
    let _ = recv!();
    send!(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    send!(
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
        "name": "scene-validate",
        "arguments": {"scene": "conditioning-lab", "project": created, "pack": "adult"}}})
    );
    let resp: Value = recv!();
    let content = get(get(&resp, "result"), "content").clone();
    let text = arr(&content)
        .first()
        .map(|c| as_str(get(c, "text")))
        .unwrap_or("");
    let called: Value = if text.is_empty() {
        Value::Null
    } else {
        serde_json::from_str(text).unwrap_or(Value::Null)
    };
    t.check(
        "MCP tools/call reaches the p5 family (scene-validate)",
        as_str(get(&called, "result")) == "valid",
        &format!(
            "resp={}",
            pyjson::dumps_default(&resp)
                .chars()
                .take(200)
                .collect::<String>()
        ),
    );
    drop(stdin);
    let _ = proc.wait();

    println!("\n{} checks, {} failures", t.checks, t.failures.len());
    if !t.failures.is_empty() {
        println!("FAILURES:");
        for f in &t.failures {
            println!("  {f}");
        }
        return std::process::ExitCode::from(1);
    }
    std::process::ExitCode::SUCCESS
}
