//! The toolbench gates: coverage against the registry's
//! own list, form generation from the registry's own
//! schemas, and parity with the CLI face — one tool per
//! face (toolbox / conversion / scene), invoked through
//! the bench and through the CLI over the same fixture,
//! plus the refusal controls.

use serde_json::{Map, Value, json};
use torogao_toolbench::{
    FieldKind, collect_args, coverage_problems, forms, invoke, outcome_json, registry_names,
};

/// A repo fixture path (fixtures live at the tree root).
fn fixture(rel: &str) -> String {
    format!("{}/../../{rel}", env!("CARGO_MANIFEST_DIR"))
}

/// Runs the CLI face in-process and returns its exit
/// code and stdout text.
fn cli(args: &[&str]) -> (i32, String) {
    let argv: Vec<String> = args.iter().map(ToString::to_string).collect();
    let mut out: Vec<u8> = Vec::new();
    let mut err: Vec<u8> = Vec::new();
    let code = torogao_cli::run(&argv, &mut out, &mut err);
    (code, String::from_utf8_lossy(&out).into_owned())
}

#[test]
fn coverage_is_complete_against_the_registry_list() {
    let bench_names: Vec<String> = forms().iter().map(|form| form.name.clone()).collect();
    // Completeness is equality with the registry's own
    // list — the count is whatever the registry carries
    // (64 at the Lane A census of record, 2026-12-07);
    // a pinned literal here went stale at the T7 landing
    // and is not re-pinned.
    assert_eq!(bench_names.len(), registry_names().len());
    assert_eq!(bench_names, registry_names());
    assert!(coverage_problems(&bench_names).is_empty());
}

#[test]
fn coverage_census_catches_a_planted_unregistered_name() {
    // Control: a name the registry does not carry must
    // be flagged, and a dropped name must be flagged —
    // a census that cannot trip proves nothing.
    let mut planted = registry_names();
    planted.push("planted-not-a-tool".to_string());
    let problems = coverage_problems(&planted);
    assert!(
        problems.iter().any(|p| p.contains("planted-not-a-tool")),
        "planted name not flagged: {problems:?}"
    );
    let mut dropped = registry_names();
    let removed = dropped.pop().expect("registry is non-empty");
    let problems = coverage_problems(&dropped);
    assert!(
        problems.iter().any(|p| p.contains(&removed)),
        "dropped name {removed} not flagged: {problems:?}"
    );
}

#[test]
fn every_form_is_generated_from_its_registered_schema() {
    for form in forms() {
        let tool = torogao_cli::registry::find_tool(&form.name).expect("form names a real tool");
        let schema: Value =
            serde_json::from_str(tool.input_schema_json).expect("registered schema parses");
        let properties = schema["properties"].as_object().expect("properties object");
        let required: Vec<&str> = schema["required"]
            .as_array()
            .map(|entries| entries.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        assert_eq!(
            form.fields.len(),
            properties.len(),
            "{}: field count must equal schema property count",
            form.name
        );
        for field in &form.fields {
            assert!(
                properties.contains_key(&field.name),
                "{}: field {} is not a schema property (hand-copied parameter?)",
                form.name,
                field.name
            );
            assert_eq!(
                field.required,
                required.contains(&field.name.as_str()),
                "{}: field {} required flag must come from the schema",
                form.name,
                field.name
            );
        }
    }
}

#[test]
fn collect_args_types_values_and_refuses_by_name() {
    let all = forms();
    let bake = all
        .iter()
        .find(|form| form.name == "audio-bake")
        .expect("audio-bake is registered");
    let mut values = Map::new();
    values.insert("wav".to_string(), json!("in.wav"));
    values.insert("recipe".to_string(), json!("recipe.json"));
    values.insert("out".to_string(), json!("curve.json"));
    values.insert("force".to_string(), json!("true"));
    let args = collect_args(bake, &values).expect("complete form collects");
    assert_eq!(args["force"], json!(true));
    assert_eq!(args["wav"], json!("in.wav"));

    // A missing required argument refuses by name.
    let mut incomplete = values.clone();
    incomplete.remove("recipe");
    let refusal = collect_args(bake, &incomplete).expect_err("missing required must refuse");
    assert!(
        refusal.contains("recipe"),
        "refusal names the field: {refusal}"
    );

    // A number field parses as a number, and junk refuses.
    let numeric = all
        .iter()
        .find_map(|form| {
            form.fields
                .iter()
                .find(|field| field.kind == FieldKind::Number)
                .map(|field| (form, field))
        })
        .expect("some registered tool takes a number");
    let mut values = Map::new();
    for field in &numeric.0.fields {
        if field.required {
            values.insert(field.name.clone(), json!("x"));
        }
    }
    values.insert(numeric.1.name.clone(), json!("3"));
    let args = collect_args(numeric.0, &values).expect("number collects");
    assert_eq!(args[numeric.1.name.as_str()], json!(3));
    values.insert(numeric.1.name.clone(), json!("not-a-number"));
    assert!(collect_args(numeric.0, &values).is_err());
}

#[test]
fn parity_toolbox_project_info_matches_the_cli() {
    let project = fixture("fixtures/example-models/aka/Aka.inx");
    let bench = invoke("project-info", &json!({ "project": project }));
    assert!(
        !bench.is_error,
        "bench call failed: {}",
        bench.error_message
    );
    let (code, stdout) = cli(&["project-info", &project]);
    assert_eq!(code, 0, "CLI project-info failed: {stdout}");
    let cli_doc: Value = serde_json::from_str(stdout.trim()).expect("CLI prints one JSON doc");
    assert_eq!(outcome_json(&bench), cli_doc);
}

/// The p5 registry handlers stamp their payload with
/// the registry envelope's `"result": "ok"` marker; the
/// CLI's p5 face prints the same document without the
/// envelope field (a pre-existing cross-face difference
/// in torogao-cli, measured 2026-12-01: the two
/// documents are otherwise key-for-key identical). The
/// parity claim for a p5 tool is therefore: the bench
/// payload carries the envelope marker, and removing
/// exactly that field leaves the CLI's document.
fn assert_p5_parity(bench_doc: &Value, cli_doc: &Value) {
    let mut stripped = bench_doc.clone();
    let envelope = stripped
        .as_object_mut()
        .expect("bench payload is an object")
        .remove("result");
    assert_eq!(envelope, Some(json!("ok")), "registry envelope marker");
    assert_eq!(&stripped, cli_doc);
}

#[test]
fn parity_conversion_glb_info_matches_the_cli() {
    let glb = fixture("estate-records/torogao-models-20261104/alma/alma.glb");
    let bench = invoke("glb-info", &json!({ "glb": glb }));
    assert!(
        !bench.is_error,
        "bench call failed: {}",
        bench.error_message
    );
    let (code, stdout) = cli(&["glb-info", &glb]);
    assert_eq!(code, 0, "CLI glb-info failed: {stdout}");
    let cli_doc: Value = serde_json::from_str(stdout.trim()).expect("CLI prints one JSON doc");
    assert_p5_parity(&outcome_json(&bench), &cli_doc);
}

#[test]
fn parity_scene_scene_info_matches_the_cli() {
    let scene = fixture("scenes/studio.json");
    let bench = invoke("scene-info", &json!({ "scene": scene }));
    assert!(
        !bench.is_error,
        "bench call failed: {}",
        bench.error_message
    );
    let (code, stdout) = cli(&["scene-info", &scene]);
    assert_eq!(code, 0, "CLI scene-info failed: {stdout}");
    let cli_doc: Value = serde_json::from_str(stdout.trim()).expect("CLI prints one JSON doc");
    assert_p5_parity(&outcome_json(&bench), &cli_doc);
}

#[test]
fn negative_controls_refuse_identically_on_both_faces() {
    // A nonexistent project: the bench's registry call
    // fails typed, the CLI exits non-zero — both refuse.
    let bench = invoke("project-info", &json!({ "project": "/nonexistent.inx" }));
    assert!(bench.is_error, "bench must refuse a missing project");
    let (code, _) = cli(&["project-info", "/nonexistent.inx"]);
    assert_ne!(code, 0, "CLI must refuse a missing project");

    // A planted invalid argument type refuses by name
    // through the registry the bench delegates to.
    let wrong_type = invoke("project-info", &json!({ "project": 42 }));
    assert!(wrong_type.is_error);
    assert_eq!(wrong_type.error_code, "invalid_arguments");

    // The disabled tool refuses through its gate on the
    // bench face exactly as on every other face.
    let disabled = invoke("apply-fixes", &json!({ "project": "x.inx" }));
    assert!(disabled.is_error);
    assert_eq!(disabled.error_code, "tool_disabled");
}
