//! P3 harness for torogao-cli (Torogao P3 gate).
//! Rust port of `tests/harness/p3/p3_harness.py`. Check names,
//! order, and verdicts are unchanged.
//!
//! Usage: p3-harness <torogao-cli> <fixtures-dir> <work-dir>
//!        <p2-fixtures-dir> <rig-check-binary>
//! Exit code 0 = all checks pass.

use serde_json::{Value, json};
use std::collections::BTreeSet;
use torogao_testkit::{
    Tally, arr, as_str, ext_of, get, load_json, read_inp, run_cmd, save_json_default, sha256_file,
    with_ext, write_inp,
};

fn series_map(doc: &Value) -> Vec<(String, Vec<f64>)> {
    arr(get(doc, "series"))
        .iter()
        .map(|s| {
            (
                as_str(get(s, "parameter")).to_string(),
                arr(get(s, "values"))
                    .iter()
                    .map(|v| v.as_f64().unwrap_or(f64::NAN))
                    .collect(),
            )
        })
        .collect()
}

fn range_of(series: &[(String, Vec<f64>)], param: &str) -> f64 {
    let vals = &series
        .iter()
        .find(|(n, _)| n == param)
        .expect("series param")
        .1;
    let max = vals.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let min = vals.iter().cloned().fold(f64::INFINITY, f64::min);
    max - min
}

#[allow(clippy::too_many_arguments)]
fn delta(
    t: &mut Tally,
    cli: &str,
    created: &str,
    workdir: &str,
    calls: &mut usize,
    driver_names: &[&str],
    param: &str,
    track: &str,
) -> f64 {
    let cfg = format!("{workdir}/drivers-one.json");
    save_json_default(&cfg, &json!({"drivers": driver_names, "seed": 7}));
    *calls += 1;
    let out = format!("{workdir}/curves-one-{}.json", calls);
    t.run(
        cli,
        &[
            "physics-preview",
            created,
            "--track",
            track,
            "--drivers",
            &cfg,
            "--out",
            &out,
        ],
        Some(0),
    );
    let d = load_json(&out);
    range_of(&series_map(&d), param)
}

fn plain(t: &mut Tally, cli: &str, created: &str, workdir: &str, track: &str, param: &str) -> f64 {
    let out = format!("{workdir}/curves-plain.json");
    t.run(
        cli,
        &["physics-preview", created, "--track", track, "--out", &out],
        Some(0),
    );
    let d = load_json(&out);
    range_of(&series_map(&d), param)
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let (cli, fixdir, workdir, p2fix, rigcheck) =
        (&args[1], &args[2], &args[3], &args[4], &args[5]);
    let cli = cli.as_str();
    std::fs::create_dir_all(workdir).expect("workdir");
    let w = |name: &str| format!("{workdir}/{name}");
    let mut t = Tally::default();

    let identity = format!("{fixdir}/identity-maren.json");
    let created = w("maren.inx");

    // -- registry growth ------------------------------------
    println!("== registry ==");
    let reg = t.run_json(cli, &["registry-dump"], Some(0));
    let names: BTreeSet<String> = arr(get(&reg, "tools"))
        .iter()
        .map(|x| as_str(get(x, "name")).to_string())
        .collect();
    let new_tools: BTreeSet<&str> = [
        "pack-info",
        "rating-check",
        "list-states",
        "apply-state",
        "expression-check",
        "tracking-check",
        "hitareas-list",
        "hitareas-author",
        "create-character",
        "writer-scaffold",
        "voice-check",
        "sfx-list",
    ]
    .into_iter()
    .collect();
    t.check(
        "registry version (3.0.0 at P3; 4.0.0 at P4; 5.0.0 since P5)",
        as_str(get(&reg, "version")) == "5.0.0",
        "",
    );
    t.check(
        "registry holds 76 tools (25 at P3, +11 in P4, +21 in P5, +7 T7, +4 Lane F spec faces, +8 Lane F defines)",
        arr(get(&reg, "tools")).len() == 76,
        &format!("got {}", arr(get(&reg, "tools")).len()),
    );
    let missing: Vec<&str> = new_tools
        .iter()
        .filter(|n| !names.contains(**n))
        .cloned()
        .collect();
    t.check(
        "all 12 P3 tools registered",
        missing.is_empty(),
        &format!("missing {missing:?}"),
    );

    // -- Item 1: packs ---------------------------------------
    println!("== packs ==");
    let adult = t.run_json(cli, &["pack-info", "adult"], Some(0))["pack"].clone();
    let ages = t.run_json(cli, &["pack-info", "all-ages"], Some(0))["pack"].clone();
    t.check(
        "adult pack: 10 governed expressions",
        arr(get(&adult, "expressions")).len() == 10,
        "",
    );
    t.check(
        "all-ages pack: 8 governed expressions",
        arr(get(&ages, "expressions")).len() == 8,
        "",
    );
    t.check(
        "packs share one format",
        as_str(get(&adult, "format")) == "torogao-pack/1"
            && as_str(get(&ages, "format")) == "torogao-pack/1",
        "",
    );
    t.check(
        "adult pack consent model is schema",
        get(get(&adult, "consentModel"), "requiredFields")
            == &json!({"adult": true, "wantsSelectedScenes": true}),
        "",
    );
    let fb = arr(get(&adult, "trackingSets"))
        .iter()
        .find(|s| as_str(get(s, "id")) == "full-body")
        .expect("full-body set")
        .clone();
    t.check(
        "full-body set completed from the mocopi table (P4 item 7)",
        as_str(get(&fb, "completeness")) == "complete"
            && get(&fb, "groupsPendingSource") == &json!([])
            && arr(get(&fb, "ids")).len() == 86,
        "",
    );

    // -- Item 8: Creator gate --------------------------------
    println!("== creator ==");
    let summary = t.run_json(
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
    t.check(
        "create-character result",
        as_str(get(&summary, "result")) == "created",
        "",
    );
    t.check(
        "created project carries 10 states",
        get(&summary, "states") == &json!(10),
        "",
    );
    t.run(cli, &["validate", &created], Some(0));
    let expr = t.run_json(
        cli,
        &["expression-check", &created, "--pack", "adult"],
        Some(0),
    );
    t.check(
        "created project passes expression coverage",
        as_str(get(&expr, "result")) == "covered" && get(&expr, "missing") == &json!([]),
        "",
    );
    let trk = t.run_json(
        cli,
        &[
            "tracking-check",
            &created,
            "--pack",
            "adult",
            "--set",
            "face-standard",
        ],
        Some(0),
    );
    t.check(
        "created project passes face-standard tracking",
        as_str(get(&trk, "result")) == "covered",
        "",
    );
    let trkfb = t.run_json(
        cli,
        &[
            "tracking-check",
            &created,
            "--pack",
            "adult",
            "--set",
            "full-body",
        ],
        Some(1),
    );
    t.check(
        "full-body set is complete; a template rig covers its 16 and reports the 70 mocopi IDs missing (P4 item 7)",
        as_str(get(&trkfb, "result")) == "findings"
            && as_str(get(&trkfb, "completeness")) == "complete"
            && arr(get(&trkfb, "missing")).len() == 70,
        "",
    );
    let export_dir = w("export-maren");
    let report = t.run_json(
        cli,
        &["export-rig", &created, "--out", &export_dir],
        Some(0),
    );
    t.check(
        "export carries the adult rating stamp",
        as_str(get(get(&report, "ratingStamp"), "rating")) == "adult"
            && get(get(&report, "ratingStamp"), "stamped") == &json!(true),
        "",
    );
    t.check(
        "stamp sidecar written",
        std::path::Path::new(&format!("{export_dir}/maren.stamp.json")).is_file(),
        "",
    );
    let model = format!("{export_dir}/maren.model.json");
    let proc = run_cmd(rigcheck, &[model], &[], 120);
    t.check(
        "export passes the model validator",
        proc.rc == 0,
        &format!(
            "{}{}",
            proc.stdout.chars().take(200).collect::<String>(),
            proc.stderr.chars().take(200).collect::<String>()
        ),
    );

    // -- Item 2: states in preview ----------------------------
    println!("== states / variants / blend shapes ==");
    let track_small = w("track-small.json");
    save_json_default(
        &track_small,
        &json!({"format": "torogao-input-track/1", "fps": 60, "steps": 120, "inputs": {}}),
    );
    let curves = w("curves-trance.json");
    t.run(
        cli,
        &[
            "physics-preview",
            &created,
            "--track",
            &track_small,
            "--state",
            "trance",
            "--out",
            &curves,
        ],
        Some(0),
    );
    let doc = load_json(&curves);
    let series = series_map(&doc);
    let eye_l = &series
        .iter()
        .find(|(n, _)| n == "ParamEyeLOpen")
        .expect("series")
        .1;
    t.check(
        "state trance drives ParamEyeLOpen to 0.3",
        eye_l.iter().all(|v| (v - 0.3).abs() < 1e-6),
        "",
    );
    t.check(
        "curve document records the state layer",
        as_str(get(&doc, "state")) == "trance",
        "",
    );
    let proc = t.run(
        cli,
        &[
            "physics-preview",
            &created,
            "--track",
            &track_small,
            "--state",
            "no-such-state",
        ],
        None,
    );
    t.check(
        "unknown state is a typed preview error",
        proc.rc == 3 && proc.stdout.contains("not stored"),
        "",
    );

    // variant + blend shape fixture (EXT surgery on a copy)
    let inp = read_inp(&created);
    let (payload, tex, sections) = (
        inp.payload.clone(),
        inp.tex_part.clone(),
        inp.sections.clone(),
    );
    let mut ext = ext_of(&sections).expect("ext");
    ext["variants"] = json!([{
        "id": "stage-3-trance",
        "label": "Stage 3",
        "recipe": {"ParamEyeLOpen": 0.3, "ParamEyeROpen": 0.3},
        "visibility": {"HairAnchor": true},
        "appearance": {"Head": {"opacity": 0.9}},
    }]);
    ext["blendshapes"] = json!([{
        "name": "CheekPuff", "parameter": "ParamMouthX",
        "deltas": [{"part": "Mouth", "amount": 0.5}],
    }]);
    ext["states"]
        .as_array_mut()
        .expect("states")
        .push(json!({"name": "puff-test", "recipe": {"CheekPuff": 0.7}}));
    let varianted = w("maren-variant.inx");
    write_inp(&varianted, &payload, &tex, &with_ext(&sections, &ext));
    t.run(cli, &["validate", &varianted], Some(0));
    let curves = w("curves-variant.json");
    t.run(
        cli,
        &[
            "physics-preview",
            &varianted,
            "--track",
            &track_small,
            "--variant",
            "stage-3-trance",
            "--out",
            &curves,
        ],
        Some(0),
    );
    let doc = load_json(&curves);
    let series = series_map(&doc);
    let eye_r = &series
        .iter()
        .find(|(n, _)| n == "ParamEyeROpen")
        .expect("series")
        .1;
    t.check(
        "variant recipe drives ParamEyeROpen to 0.3",
        eye_r.iter().all(|v| (v - 0.3).abs() < 1e-6),
        "",
    );
    let curves = w("curves-blend.json");
    t.run(
        cli,
        &[
            "physics-preview",
            &varianted,
            "--track",
            &track_small,
            "--state",
            "puff-test",
            "--out",
            &curves,
        ],
        Some(0),
    );
    let doc = load_json(&curves);
    let series = series_map(&doc);
    let mouth_x = &series
        .iter()
        .find(|(n, _)| n == "ParamMouthX")
        .expect("series")
        .1;
    t.check(
        "state targets a blend shape, folded to ParamMouthX 0.7",
        mouth_x.iter().all(|v| (v - 0.7).abs() < 1e-6),
        "",
    );

    // variant referencing an unknown part -> typed error
    let mut ext2 = ext.clone();
    ext2["variants"] = json!([{"id": "bad", "recipe": {}, "visibility": {"NoSuchPart": true}}]);
    let bad_variant = w("maren-bad-variant.inx");
    write_inp(&bad_variant, &payload, &tex, &with_ext(&sections, &ext2));
    let val = t.run_json(cli, &["validate", &bad_variant], Some(1));
    let codes: BTreeSet<String> = arr(get(&val, "findings"))
        .iter()
        .map(|f| as_str(get(f, "code")).to_string())
        .collect();
    t.check(
        "unknown-part variant fires TG-VARIANT-UNKNOWN-PART",
        codes.contains("TG-VARIANT-UNKNOWN-PART"),
        &format!("{codes:?}"),
    );

    // -- Item 3: coverage failure fixture ----------------------
    println!("== expression coverage failure ==");
    let mut ext3 = ext.clone();
    ext3["states"] = Value::Array(
        arr(get(&ext3, "states"))
            .iter()
            .filter(|s| as_str(get(s, "name")) != "bliss")
            .cloned()
            .collect(),
    );
    ext3["variants"] = json!([]);
    ext3["blendshapes"] = json!([]);
    let broken = w("maren-missing-bliss.inx");
    write_inp(&broken, &payload, &tex, &with_ext(&sections, &ext3));
    let expr = t.run_json(
        cli,
        &["expression-check", &broken, "--pack", "adult"],
        Some(1),
    );
    t.check(
        "missing governed name is listed",
        get(&expr, "missing") == &json!(["bliss"])
            && as_str(get(&expr, "code")) == "TG-EXPR-MISSING",
        &torogao_testkit::pyjson::dumps_default(&expr)
            .chars()
            .take(200)
            .collect::<String>(),
    );

    // -- Item 1 gates: rating fixtures -------------------------
    println!("== rating gates ==");
    let mut ext4 = ext.clone();
    ext4["meta"]["lane"] = json!("all-ages");
    let mismatch = w("maren-lane-mismatch.inx");
    write_inp(&mismatch, &payload, &tex, &with_ext(&sections, &ext4));
    let val = t.run_json(cli, &["validate", &mismatch], Some(1));
    let codes: BTreeSet<String> = arr(get(&val, "findings"))
        .iter()
        .map(|f| as_str(get(f, "code")).to_string())
        .collect();
    t.check(
        "adult under all-ages lane fires TG-RATING-LANE-MISMATCH",
        codes.contains("TG-RATING-LANE-MISMATCH"),
        &format!("{codes:?}"),
    );
    t.run(cli, &["rating-check", &mismatch], Some(1));
    t.run(
        cli,
        &["export-rig", &mismatch, "--out", &w("export-mismatch")],
        Some(4),
    );

    let mut ext5 = ext.clone();
    ext5["meta"].as_object_mut().expect("meta").remove("basis");
    let nostamp = w("maren-stamp-missing.inx");
    write_inp(&nostamp, &payload, &tex, &with_ext(&sections, &ext5));
    let val = t.run_json(cli, &["validate", &nostamp], Some(1));
    let codes: BTreeSet<String> = arr(get(&val, "findings"))
        .iter()
        .map(|f| as_str(get(f, "code")).to_string())
        .collect();
    t.check(
        "missing stamp field fires TG-RATING-STAMP-MISSING",
        codes.contains("TG-RATING-STAMP-MISSING"),
        &format!("{codes:?}"),
    );

    // -- Item 4: glue visibility --------------------------------
    println!("== glue ==");
    let mut payload_obj: Value = serde_json::from_slice(&payload).expect("payload json");
    payload_obj["glue"] = json!([{"a": 1, "b": 2, "weight": 0.5}]);
    let glued = w("maren-glued.inx");
    write_inp(
        &glued,
        torogao_testkit::pyjson::dumps_default(&payload_obj).as_bytes(),
        &tex,
        &sections,
    );
    let val = t.run_json(cli, &["validate", &glued], Some(1));
    let codes: BTreeSet<String> = arr(get(&val, "findings"))
        .iter()
        .map(|f| as_str(get(f, "code")).to_string())
        .collect();
    t.check(
        "glue is reported, never silently dropped",
        codes.contains("TG-GLUE-UNMAPPED"),
        &format!("{codes:?}"),
    );
    let insp = t.run_json(cli, &["inspect", &glued], Some(0));
    t.check(
        "inspect counts the glue records",
        get(get(&insp, "extension"), "glueRecords") == &json!(1),
        "",
    );

    // -- Item 6: ambient drivers --------------------------------
    println!("== ambient drivers ==");
    let track60 = w("track-60s.json");
    save_json_default(
        &track60,
        &json!({"format": "torogao-input-track/1", "fps": 60, "steps": 3600, "inputs": {}}),
    );
    let drivers = format!("{fixdir}/drivers-idle.json");
    let mut hashes = Vec::new();
    for i in 0..3 {
        let out = w(&format!("curves-idle-{i}.json"));
        t.run(
            cli,
            &[
                "physics-preview",
                &created,
                "--track",
                &track60,
                "--drivers",
                &drivers,
                "--out",
                &out,
            ],
            Some(0),
        );
        hashes.push(sha256_file(&out));
    }
    t.check(
        "60 s idle replay is byte-stable across 3 runs",
        hashes[0] == hashes[1] && hashes[1] == hashes[2],
        &format!("{hashes:?}"),
    );
    let idle = load_json(&w("curves-idle-0.json"));
    let idle_series = series_map(&idle);
    t.check(
        "breath driver moves ParamBreath",
        range_of(&idle_series, "ParamBreath") > 0.5,
        "",
    );
    let eye = &idle_series
        .iter()
        .find(|(n, _)| n == "ParamEyeLOpen")
        .expect("series")
        .1;
    t.check(
        "blink driver closes ParamEyeLOpen sometimes",
        eye.iter().cloned().fold(f64::INFINITY, f64::min) < 0.05
            && eye.iter().cloned().fold(f64::NEG_INFINITY, f64::max) > 0.95,
        "",
    );
    t.check(
        "sway driver moves ParamAngleZ",
        range_of(&idle_series, "ParamAngleZ") > 1.0,
        "",
    );

    let mut delta_calls = 0usize;
    let breath_delta = delta(
        &mut t,
        cli,
        &created,
        workdir,
        &mut delta_calls,
        &["breath"],
        "ParamBreath",
        &track60,
    );
    let breath_plain = plain(&mut t, cli, &created, workdir, &track_small, "ParamBreath");
    t.check(
        "driver delta: breath alone moves ParamBreath",
        breath_delta > 0.5 && breath_plain == 0.0,
        "",
    );
    let blink_delta = delta(
        &mut t,
        cli,
        &created,
        workdir,
        &mut delta_calls,
        &["blink"],
        "ParamEyeLOpen",
        &track_small,
    );
    t.check(
        "driver delta: blink alone closes the eyes",
        blink_delta > 0.9,
        "",
    );
    let sway_delta = delta(
        &mut t,
        cli,
        &created,
        workdir,
        &mut delta_calls,
        &["sway"],
        "ParamAngleZ",
        &track_small,
    );
    t.check(
        "driver delta: sway alone moves ParamAngleZ",
        sway_delta > 1.0,
        "",
    );

    // saccade needs eyeball parameters: add them by payload surgery.
    let mut payload_obj: Value = serde_json::from_slice(&payload).expect("payload json");
    for (uuid, name) in [(777001, "ParamEyeBallX"), (777002, "ParamEyeBallY")] {
        payload_obj["param"]
            .as_array_mut()
            .expect("param")
            .push(json!({
            "uuid": uuid, "name": name, "is_vec2": false,
            "min": [-1.0, 0.0], "max": [1.0, 0.0], "defaults": [0.0, 0.0],
            "axis_points": [[-1.0, 0.0, 1.0], [0.0]], "bindings": []}));
    }
    let eyeball = w("maren-eyeball.inx");
    write_inp(
        &eyeball,
        torogao_testkit::pyjson::dumps_default(&payload_obj).as_bytes(),
        &tex,
        &sections,
    );
    let cfg = w("drivers-saccade.json");
    save_json_default(&cfg, &json!({"drivers": ["saccade"], "seed": 7}));
    let out = w("curves-saccade.json");
    t.run(
        cli,
        &[
            "physics-preview",
            &eyeball,
            "--track",
            &track60,
            "--drivers",
            &cfg,
            "--out",
            &out,
        ],
        Some(0),
    );
    let d = load_json(&out);
    let s = series_map(&d);
    let ebx = &s
        .iter()
        .find(|(n, _)| n == "ParamEyeBallX")
        .expect("series")
        .1;
    let mut distinct: Vec<String> = ebx.iter().map(|v| v.to_bits().to_string()).collect();
    distinct.sort();
    distinct.dedup();
    t.check(
        "driver delta: saccade moves ParamEyeBallX in steps",
        range_of(&s, "ParamEyeBallX") > 0.3 && distinct.len() > 2,
        "",
    );

    // -- Item 7: hit areas ---------------------------------------
    println!("== hit areas ==");
    let authored = w("maren-hit.inx");
    let spec = format!("{fixdir}/hitareas.json");
    t.run(
        cli,
        &[
            "hitareas-author",
            &created,
            "--spec",
            &spec,
            "--out",
            &authored,
        ],
        Some(0),
    );
    let back = t.run_json(cli, &["hitareas-list", &authored], Some(0));
    let want = load_json(&spec)["hitAreas"].clone();
    t.check(
        "hit areas round-trip identical",
        get(&back, "hitAreas") == &want,
        &torogao_testkit::pyjson::dumps_default(get(&back, "hitAreas"))
            .chars()
            .take(200)
            .collect::<String>(),
    );
    t.run(cli, &["validate", &authored], Some(0));
    let proc = t.run(
        cli,
        &[
            "hitareas-author",
            &created,
            "--spec",
            &format!("{fixdir}/hitareas-broken.json"),
            "--out",
            &w("maren-hit-bad.inx"),
        ],
        Some(1),
    );
    t.check(
        "unknown-part hit area refuses the write",
        proc.stdout.contains("TG-HITAREA-UNKNOWN-PART"),
        "",
    );

    // -- Item 10: writer core -------------------------------------
    println!("== writer ==");
    let scaffold_path = w("scaffold.json");
    let scaf = t.run_json(
        cli,
        &[
            "writer-scaffold",
            "--character",
            &identity,
            "--pack",
            "adult",
            "--kink",
            "conditioning",
            "--stage",
            "0",
            "--sfx",
            "cue-chime",
            "--out",
            &scaffold_path,
        ],
        Some(0),
    );
    t.check(
        "scaffold offered for an in-vector kink",
        as_str(get(&scaf, "result")) == "scaffold",
        "",
    );
    let checks_obj = get(&scaf, "checks");
    let all_pass = checks_obj
        .as_object()
        .map(|m| m.values().all(|v| v == &json!("pass")))
        .unwrap_or(false);
    t.check(
        "scaffold checks all pass",
        all_pass,
        &torogao_testkit::pyjson::dumps_default(checks_obj),
    );
    t.check(
        "refrain is character-exact",
        as_str(get(&scaf, "refrain")) == "Steady hands, steady heart.",
        "",
    );
    let cue = &get(&scaf, "sceneScript")["audioCues"][0];
    t.check(
        "SFX cue attaches with a complete manifest hash",
        as_str(get(cue, "sfx")) == "cue-chime" && as_str(get(cue, "recipeSha256")).len() == 64,
        "",
    );
    t.check(
        "scaffold voice ref carries the anchor version",
        get(get(get(&scaf, "sceneScript"), "voiceRef"), "anchorVersion") == &json!(1),
        "",
    );
    let gap = t.run_json(
        cli,
        &[
            "writer-scaffold",
            "--character",
            &identity,
            "--pack",
            "adult",
            "--kink",
            "feeding",
            "--stage",
            "0",
        ],
        Some(1),
    );
    t.check(
        "out-of-vector kink produces the gap report",
        as_str(get(&gap, "result")) == "gap-report"
            && as_str(get(&gap, "code")) == "TG-WRITER-GAP"
            && arr(get(&gap, "missingCanon"))
                .iter()
                .any(|m| as_str(m).contains("feeding")),
        &torogao_testkit::pyjson::dumps_default(&gap)
            .chars()
            .take(300)
            .collect::<String>(),
    );
    let scaf4 = t.run_json(
        cli,
        &[
            "writer-scaffold",
            "--character",
            &identity,
            "--pack",
            "adult",
            "--kink",
            "hypnosis",
            "--stage",
            "4",
        ],
        Some(0),
    );
    t.check(
        "rupture line lands at its structural slot, verbatim",
        as_str(get(&scaf4, "ruptureLine"))
            == "The hands everyone trusts are mine to steady — or to still.",
        "",
    );
    let mut ident_obj = load_json(&identity);
    ident_obj
        .as_object_mut()
        .expect("identity")
        .remove("refrain");
    let noref = w("identity-norefrain.json");
    save_json_default(&noref, &ident_obj);
    let gap = t.run_json(
        cli,
        &[
            "writer-scaffold",
            "--character",
            &noref,
            "--pack",
            "adult",
            "--kink",
            "hypnosis",
            "--stage",
            "0",
        ],
        Some(1),
    );
    t.check(
        "missing refrain is a named gap, not an invention",
        as_str(get(&gap, "result")) == "gap-report"
            && arr(get(&gap, "missingCanon"))
                .iter()
                .any(|m| as_str(m).contains("refrain")),
        "",
    );

    // -- Item 11: voice + SFX --------------------------------------
    println!("== voice / sfx ==");
    t.run(cli, &["voice-check", &identity], Some(0));
    let bad = t.run_json(
        cli,
        &["voice-check", &format!("{fixdir}/voice-bad.json")],
        Some(1),
    );
    let codes: BTreeSet<String> = arr(get(&bad, "findings"))
        .iter()
        .map(|f| as_str(get(f, "code")).to_string())
        .collect();
    t.check(
        "non-estate provenance is a validation error",
        codes.contains("TG-VOICE-PROVENANCE"),
        &format!("{codes:?}"),
    );
    let index = t.run_json(cli, &["sfx-list"], Some(0));
    let ids: BTreeSet<String> = arr(get(&index, "entries"))
        .iter()
        .map(|e| as_str(get(e, "id")).to_string())
        .collect();
    t.check(
        "SFX library lists its entries",
        ids == BTreeSet::from(["cue-chime".to_string(), "room-bed".to_string()]),
        &format!("{ids:?}"),
    );

    // -- Item 0: stepping regression --------------------------------
    println!("== item 0 regression ==");
    let rich = format!("{p2fix}/rich.inx");
    let track = format!("{p2fix}/rich-track.json");
    let out = w("curves-rich.json");
    t.run(
        cli,
        &["physics-preview", &rich, "--track", &track, "--out", &out],
        Some(0),
    );
    let d = load_json(&out);
    let s = series_map(&d);
    t.check(
        "corrected rich fixture steps cleanly, HeadTurn moves",
        range_of(&s, "HeadTurn") > 1.0,
        "",
    );
    t.check(
        "HairSway moves under its automation (D16 landed, P4)",
        range_of(&s, "HairSway") > 0.5,
        "",
    );

    println!("\n{} checks, {} failures", t.checks, t.failures.len());
    if !t.failures.is_empty() {
        println!("FAILED: {}", t.failures.join(", "));
        return std::process::ExitCode::from(1);
    }
    std::process::ExitCode::SUCCESS
}
