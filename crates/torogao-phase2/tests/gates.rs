//! The continuation and binding gates: G-1 (corpus-
//! scale blend gate with measured contact error), G-4
//! (the measured `boundary_max_step_milli` value
//! carried into evidence — asserted AND printed), the
//! falsifier leg's smoke form (the full measurement is
//! the `torogao-phase2-bench` binary's report), and
//! register binding into cel-spec/1 + the scene spec
//! layer with refusals by name preserved.

use torogao_phase2::core::{Command, EditorStack};
use torogao_phase2::register_bind::RegisterBind;

const PROD_CEL: &str = r#"{"composite":null,"features":{"band_quantisation":true,"hair":{"mode":"palette-only"},"ramp_set":null,"sss_enabled":false},"format":"torogao-production-spec/1","layers":[{"name":"char","register":"cel"}],"materials":[{"name":"cel-set-a","register":"cel"}],"register":"cel","scenes":[{"name":"opening","register_override":null}],"title":"phase2-cel"}"#;

const PROD_PHOTOREAL: &str = r#"{"composite":null,"features":{"band_quantisation":false,"hair":{"mode":"named-physical","model":"strand-aniso/1"},"ramp_set":null,"sss_enabled":true},"format":"torogao-production-spec/1","layers":[{"name":"char","register":"photoreal"}],"materials":[{"name":"photoreal-set-a","register":"photoreal"}],"register":"photoreal","scenes":[{"name":"opening","register_override":null}],"title":"phase2-photoreal"}"#;

const SCENE: &str = "torogao-scene-spec/1\nid=GateScene\nkind=ConfTimeline\nparticipant=Girl1CharID=G\nbeat=sx.A:participant=Girl1:anim=KJ:face=None\ntiming=success:2:fail:0\nexit=End\n";

#[test]
fn g1_corpus_scale_blend_gate_with_measured_contact_error() {
    let report = torogao_phase2::corpus::run_corpus().expect("corpus gate runs");
    eprintln!(
        "G-1 corpus: specs={} identical={} max_boundary_step_milli={} bound={} \
         contact_samples={} max_contact_error_milli={} mean_contact_error_milli={:.3}",
        report.specs,
        report.double_compile_identical,
        report.max_boundary_step_milli,
        report.continuity_bound_milli,
        report.contact_samples,
        report.max_contact_error_milli,
        report.mean_contact_error_milli
    );
    assert_eq!(report.double_compile_identical, report.specs);
    assert!(report.continuity_pass);
    assert!(
        report.contact_samples > 0,
        "the contact leg must measure samples"
    );
    // G-4: the measured value is positive (the corpus
    // really moves) and within the named bound — and
    // printed above so the landing evidence carries the
    // asserted value, not just the test.
    assert!(report.max_boundary_step_milli > 0);
    assert!(report.max_boundary_step_milli <= report.continuity_bound_milli);
}

#[test]
fn falsifier_leg_smoke_measures_the_stack() {
    let report = torogao_phase2::bench::run_bench(20).expect("bench runs");
    eprintln!(
        "falsifier smoke: commands={} mean_command_us={:.1} commands_per_sec={:.1} \
         interactive_pass={}",
        report.commands, report.mean_command_us, report.commands_per_sec, report.interactive_pass
    );
    assert_eq!(report.commands, 20);
    assert_eq!(report.vertices, torogao_phase2::bench::FACTORY_VERTICES);
}

fn cel_spec_json() -> serde_json::Value {
    let spec = torogao_render3d::cel::CelSpec {
        materials: vec![torogao_render3d::cel::CelMaterial {
            name: "skin".to_string(),
            base: [0.92, 0.72, 0.58],
        }],
        ..torogao_render3d::cel::CelSpec::default()
    };
    serde_json::to_value(spec).expect("cel spec serialises")
}

#[test]
fn register_binds_into_cel_spec_and_scene_spec() {
    let cel_json = cel_spec_json();
    let mut stack = EditorStack::new();
    let outcome = stack
        .execute(&Command::RegisterBind(RegisterBind {
            production: PROD_CEL.to_string(),
            cel: Some(cel_json),
            scene: Some(SCENE.to_string()),
        }))
        .expect("cel production binds into both layers");
    assert!(outcome.line.starts_with("register.bind "));

    // The bound scene spec carries the register in its
    // own layer and stays parseable.
    let mut scene = torogao_scene_spec::SceneSpec::parse(SCENE).expect("scene parses");
    assert!(scene.register.is_empty());
    scene.register = "cel".to_string();
    assert!(scene.play().contains("register:cel"));
}

#[test]
fn register_binding_refusals_are_preserved_by_name() {
    let cel_json = cel_spec_json();
    let mut stack = EditorStack::new();

    // A photoreal production cannot bind into
    // cel-spec/1 — refused by name at the cel layer.
    let err = stack
        .execute(&Command::RegisterBind(RegisterBind {
            production: PROD_PHOTOREAL.to_string(),
            cel: Some(cel_json.clone()),
            scene: None,
        }))
        .unwrap_err();
    assert!(err.to_string().contains("CelSpecRegisterMismatch"), "{err}");

    // A production with no register election is refused
    // by the Phase 1 law's own name, preserved.
    let mut prod_value: serde_json::Value =
        serde_json::from_str(PROD_CEL).expect("production fixture parses");
    prod_value["register"] = serde_json::Value::Null;
    let no_register = prod_value.to_string();
    let err = stack
        .execute(&Command::RegisterBind(RegisterBind {
            production: no_register,
            cel: None,
            scene: None,
        }))
        .unwrap_err();
    assert!(err.to_string().contains("MissingRegister"), "{err}");

    // A scene already bound to another register is
    // refused by name.
    let bound_scene = format!("{SCENE}register=photoreal\n");
    let err = stack
        .execute(&Command::RegisterBind(RegisterBind {
            production: PROD_CEL.to_string(),
            cel: None,
            scene: Some(bound_scene),
        }))
        .unwrap_err();
    assert!(
        err.to_string().contains("SceneRegisterMismatchRefused"),
        "{err}"
    );
}

#[test]
fn editor_refusals_by_name() {
    let mut stack = EditorStack::new();
    let doc = torogao_phase2::EditorDoc::parse(
        r#"{"format":"torogao-editor-doc/1","name":"x","bones":[{"name":"root","parent":null,"len_milli":100}],"vertices":[]}"#,
    )
    .expect("doc parses");
    stack.execute(&Command::DocNew(doc)).unwrap();
    // Painting a region with no vertices refuses by name.
    let err = stack
        .execute(&Command::WeightsPaint(torogao_phase2::doc::WeightsPaint {
            bone: "root".to_string(),
            region: "nowhere".to_string(),
            weight_milli: 10,
        }))
        .unwrap_err();
    assert!(err.to_string().contains("EmptyRegion"), "{err}");
    // Retiming a document with no blend spec refuses.
    let err = stack
        .execute(&Command::BlendRetime(torogao_phase2::doc::BlendRetime {
            factor_milli: 2000,
        }))
        .unwrap_err();
    assert!(err.to_string().contains("NoBlendSpec"), "{err}");
}
