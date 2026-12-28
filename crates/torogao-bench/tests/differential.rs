//! Differentials against ground truth captured from the Python
//! originals BEFORE conversion (KC8 pattern): the fixtures under
//! `tests/gt/` were produced by running census.py, clipmath.py,
//! clipdoc.py and bake_gate.py themselves over deterministic
//! synthetic inputs (generator of record kept with the lane
//! record). Float comparisons are exact: both sides parse the
//! same JSON text and compute in f64 in the same order.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};
use torogao_bench::{bake_gate, census, clipdoc, clipmath};

fn gt_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/gt")
}

fn gt() -> Value {
    let text = std::fs::read_to_string(gt_dir().join("gt.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// Exact numeric-aware equality for expected/actual values whose
/// float leaves must match bit for bit after JSON round-trip.
fn assert_value_eq(expected: &Value, actual: &Value, what: &str) {
    assert!(
        clipdoc::deep_equal(expected, actual),
        "{what} differs\nexpected: {expected}\nactual:   {actual}"
    );
}

#[test]
fn census_matches_python() {
    let g = gt();
    for name in ["census1", "census2"] {
        let file = format!("{name}.glb");
        let got = census::census_glb(&gt_dir().join(&file)).unwrap();
        let mut expected = g[name].clone();
        expected["path"] = json!(gt_dir().join(&file).display().to_string());
        assert_value_eq(&expected, &got, name);
    }
}

#[test]
fn clipmath_matches_python() {
    let g = gt();
    let doc_text = std::fs::read_to_string(gt_dir().join("gt_doc.json")).unwrap();
    let doc: Value = serde_json::from_str(&doc_text).unwrap();

    for (frame, expected) in g["eval_all"].as_object().unwrap() {
        let frame: i64 = frame.parse().unwrap();
        let got: Vec<Value> = clipmath::evaluate_all(&doc, frame)
            .iter()
            .map(|(id, v)| json!([id, v]))
            .collect();
        assert_value_eq(&json!(got), expected, &format!("evaluate_all({frame})"));
    }
    assert_eq!(
        clipmath::clip_digest(&doc, 0, 25),
        g["digest_loop"].as_str().unwrap()
    );
    assert_eq!(
        clipmath::clip_digest(&doc, 7, 13),
        g["digest_offset"].as_str().unwrap()
    );
    let closure: Vec<Value> = clipmath::loop_closure(&doc)
        .unwrap()
        .iter()
        .map(|(id, w)| json!([id, w]))
        .collect();
    assert_value_eq(&json!(closure), &g["loop_closure"], "loop_closure");

    let mut noloop = doc.clone();
    noloop["loop"] = Value::Null;
    assert!(clipmath::loop_closure(&noloop).is_none());
    assert_eq!(
        clipmath::clip_digest(&noloop, 0, 30),
        g["digest_noloop"].as_str().unwrap()
    );

    let fl: Vec<i64> = (0..15).map(|t| clipmath::frame_at(&doc, t)).collect();
    assert_value_eq(&json!(fl), &g["frame_at_loop"], "frame_at loop");
    let fnl: Vec<i64> = (0..15).map(|t| clipmath::frame_at(&noloop, t)).collect();
    assert_value_eq(&json!(fnl), &g["frame_at_noloop"], "frame_at noloop");

    let b = &g["bezier"];
    assert_eq!(
        clipmath::bezier_out_tangent(0.25, 0.75, 6.0),
        b["out"].as_f64().unwrap()
    );
    assert_eq!(
        clipmath::bezier_in_tangent(1.0, 0.5, 6.0),
        b["in"].as_f64().unwrap()
    );
    let hr = clipmath::hermite_handle_right(2.0, 0.25, 0.5, 6.0);
    assert_value_eq(&json!([hr.0, hr.1]), &b["hr"], "hermite_handle_right");
    let hl = clipmath::hermite_handle_left(8.0, 1.0, 0.25, 6.0);
    assert_value_eq(&json!([hl.0, hl.1]), &b["hl"], "hermite_handle_left");
}

#[test]
fn clipdoc_matches_python() {
    let g = gt();
    let dir = gt_dir();

    let rid = clipdoc::rig_identity(&dir.join("hier.json")).unwrap();
    assert_eq!(rid, g["rig_identity"].as_str().unwrap());

    let d = clipdoc::new_document("walk", &"ab".repeat(32), (30, 1), 0, 48, Some((4, 44)));
    assert_value_eq(&g["new_document"], &d, "new_document");

    let mut d = clipdoc::new_document("walk", &"ab".repeat(32), (30, 1), 0, 48, Some((4, 44)));
    clipdoc::append_op(&mut d, "human", "sess-1", "created");
    clipdoc::append_op(&mut d, "agent", "sess-1", &"x".repeat(200));
    clipdoc::append_op(&mut d, "converter", "sess-2", &"é".repeat(70));
    assert_value_eq(&g["op_log"], &d["op_log"], "op_log truncation");

    // add_channel: sorting, last-key step forcing, tangent discipline.
    let keys: Vec<Value> = serde_json::from_str(
        r#"[
        {"frame": 10, "value": [0.0, 0.0, 0.0], "interp": "linear"},
        {"frame": 0, "value": [1.0, 2.0, 3.0], "interp": "cubic",
         "out_tangent": [0.0, 0.0, 0.0], "in_tangent": [9.0, 9.0, 9.0]},
        {"frame": 5, "value": [0.5, 0.5, 0.5], "interp": "linear",
         "in_tangent": [0.1, 0.2, 0.3], "out_tangent": [7.0, 7.0, 7.0],
         "key_type": "breakdown"}
    ]"#,
    )
    .unwrap();
    let mut d2 = clipdoc::new_document("c", &"cd".repeat(32), (24, 1), 0, 10, None);
    clipdoc::add_channel(&mut d2, "joint", "hips", "translation", keys).unwrap();
    assert_value_eq(&g["add_channel_ok"], &d2["channels"], "add_channel_ok");

    // Refusals, messages verbatim.
    let errs = &g["add_channel_errors"];
    let try_add = |keys: Vec<Value>, doc: Option<&mut Value>| -> Option<String> {
        let mut fresh;
        let doc = match doc {
            Some(d) => d,
            None => {
                fresh = clipdoc::new_document("e", &"ef".repeat(32), (30, 1), 0, 10, None);
                &mut fresh
            }
        };
        clipdoc::add_channel(doc, "joint", "hips", "translation", keys)
            .err()
            .map(|e| e.to_string())
    };
    let kv = |s: &str| -> Vec<Value> { serde_json::from_str(s).unwrap() };
    assert_eq!(
        try_add(
            kv(r#"[{"frame": 0, "value": 0.0, "interp": "step"}]"#),
            Some(&mut d2)
        ),
        errs["dup"].as_str().map(str::to_string)
    );
    assert_eq!(
        try_add(
            kv(r#"[{"frame": 5, "value": 0.0, "interp": "step"},
                   {"frame": 5, "value": 1.0, "interp": "step"}]"#),
            None
        ),
        errs["nonincr"].as_str().map(str::to_string)
    );
    assert_eq!(
        try_add(
            kv(r#"[{"frame": 0, "value": 0.0, "interp": "cubic"},
                   {"frame": 5, "value": 1.0, "interp": "step"}]"#),
            None
        ),
        errs["no_out"].as_str().map(str::to_string)
    );
    assert_eq!(
        try_add(
            kv(
                r#"[{"frame": 0, "value": 0.0, "interp": "cubic", "out_tangent": 0.0},
                   {"frame": 5, "value": 1.0, "interp": "step"}]"#
            ),
            None
        ),
        errs["no_in"].as_str().map(str::to_string)
    );
    assert_eq!(
        try_add(
            kv(r#"[{"frame": 0, "value": 0.0, "interp": "step", "key_type": "weird"}]"#),
            None
        ),
        errs["bad_keytype"].as_str().map(str::to_string)
    );

    // write_document bytes match the Python writer byte for byte.
    let out = std::env::temp_dir().join("torogao-bench-written.json");
    clipdoc::write_document(&d2, &out).unwrap();
    let bytes = std::fs::read_to_string(&out).unwrap();
    assert_eq!(bytes, g["write_document_bytes"].as_str().unwrap());

    let loaded = clipdoc::load_document(&out).unwrap();
    assert!(clipdoc::document_equal(&loaded, &d2));
    assert!(clipdoc::channels_equal(&d2, &loaded));
    let d3 = clipdoc::new_document("c", &"cd".repeat(32), (24, 1), 0, 10, None);
    assert!(!clipdoc::document_equal(&d2, &d3));

    let bad = clipdoc::load_document(&dir.join("bad.json")).unwrap_err();
    assert_eq!(
        bad.to_string(),
        format!(
            "{} is not a {} document",
            dir.join("bad.json").display(),
            clipdoc::FORMAT
        )
    );
    // The Python original's message for the same refusal, with
    // its own path prefix, is in the ground truth.
    assert!(
        g["load_bad_error"]
            .as_str()
            .unwrap()
            .ends_with("bad.json is not a torogao-motion-clip/2 document")
    );
}

#[test]
fn bake_gate_matches_python() {
    let g = gt();
    let dir = gt_dir();
    for name in ["bake_good", "bake_bad", "bake_nocreator"] {
        let key = format!("bake_{name}");
        let got =
            bake_gate::run(&dir.join(format!("{name}.glb")), &dir.join("record.json")).unwrap();
        let mut expected = g[&key]["report"].clone();
        expected["glb"] = json!(dir.join(format!("{name}.glb")).display().to_string());
        assert_value_eq(&expected, &got, name);
        let want_exit = g[&key]["exit"].as_i64().unwrap();
        assert_eq!(
            if got["ok"].as_bool() == Some(true) {
                0
            } else {
                1
            },
            want_exit
        );
    }
}

#[test]
fn bake_gate_bin_exit_and_report() {
    // The planted control at the binary surface: the bad GLB
    // (no channel step, Body_ survives) must exit 1.
    let dir = gt_dir();
    let bin = env!("CARGO_BIN_EXE_bake-gate");
    for (name, want) in [("bake_good", 0), ("bake_bad", 1), ("bake_nocreator", 1)] {
        let out = Command::new(bin)
            .arg(dir.join(format!("{name}.glb")))
            .arg(dir.join("record.json"))
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(want), "{name} exit");
        let parsed: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(parsed["ok"].as_bool(), Some(want == 0), "{name} ok flag");
    }
}

#[test]
fn twin_run_determinism() {
    let doc_text = std::fs::read_to_string(gt_dir().join("gt_doc.json")).unwrap();
    let doc: Value = serde_json::from_str(&doc_text).unwrap();
    assert_eq!(
        clipmath::clip_digest(&doc, 0, 25),
        clipmath::clip_digest(&doc, 0, 25)
    );
    let a = census::census_glb(&gt_dir().join("census1.glb")).unwrap();
    let b = census::census_glb(&gt_dir().join("census1.glb")).unwrap();
    assert_value_eq(&a, &b, "census twin run");
}

/// The H2 gate's G0 check, re-run on the Rust route: clipmath
/// reproduces the H1 evaluator's pinned golden digests (pins
/// read from the Rust test source itself, as the Python gate
/// read them), and the loop-hold clip closes exactly.
#[test]
fn h2_g0_golden_digests() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let source = std::fs::read_to_string(root.join("torogao-runtime/tests/clip_eval.rs")).unwrap();
    let golden_dir = root.join("torogao-format/tests/golden/motion-clip-2");

    // Extract golden("name").digest(0, N), "hash" pins by scanning,
    // the same shape the Python gate's regex matched.
    let mut pins: Vec<(String, i64, String)> = Vec::new();
    let mut rest = source.as_str();
    while let Some(at) = rest.find("golden(\"") {
        rest = &rest[at + "golden(\"".len()..];
        let name_end = rest.find('"').unwrap();
        let name = rest[..name_end].to_string();
        // Only a call immediately followed by .digest(0, N) is a
        // pin; other golden("...") calls are plain clip loads.
        let Some(after) = rest[name_end..].strip_prefix("\").digest(0, ") else {
            rest = &rest[name_end..];
            continue;
        };
        rest = after;
        let n_end = rest.find(')').unwrap();
        let ticks: i64 = rest[..n_end].trim().parse().unwrap();
        let q = rest.find('"').unwrap();
        rest = &rest[q + 1..];
        let h_end = rest.find('"').unwrap();
        let hash = rest[..h_end].to_string();
        if hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            pins.push((name, ticks, hash));
        }
    }
    assert!(pins.len() >= 3, "could not extract digest pins: {pins:?}");
    for (name, ticks, pin) in &pins {
        let mut path = golden_dir.join(format!("{name}.clip.json"));
        if !path.exists() {
            path = golden_dir.join(format!("{name}.json"));
        }
        let doc = clipdoc::load_document(&path).unwrap();
        assert_eq!(
            &clipmath::clip_digest(&doc, 0, *ticks),
            pin,
            "golden {name} digest"
        );
    }
    let doc = clipdoc::load_document(&golden_dir.join("loop-hold.clip.json")).unwrap();
    let closure = clipmath::loop_closure(&doc).unwrap();
    assert!(
        closure.iter().all(|(_, worst)| *worst == 0.0),
        "loop-hold must close exactly: {closure:?}"
    );
}
