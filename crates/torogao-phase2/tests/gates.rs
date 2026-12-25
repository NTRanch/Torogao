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
fn f2_file_driven_corpus_reproduces_the_landed_numbers() {
    // Cure F-2: the gate run of record is over the
    // frozen corpus FILES. Because the frozen files are
    // byte-identical to the generated specs, the
    // file-driven run must reproduce the landed corpus
    // numbers exactly (Phase 2 landing evidence).
    let dir = torogao_phase2::corpus::corpus_dir();
    let report = torogao_phase2::corpus::run_corpus_from_files(&dir)
        .expect("file-driven corpus gate runs over the frozen files");
    assert_eq!(report.specs, 64);
    assert_eq!(report.double_compile_identical, 64);
    assert_eq!(report.max_boundary_step_milli, 175);
    assert_eq!(report.contact_samples, 1408);
    assert_eq!(report.max_contact_error_milli, 54);
    assert_eq!(report.mean_contact_error_milli, 8.183238636363637);
    assert!(report.continuity_pass);
}

#[test]
fn f2_generator_reproduces_frozen_corpus_bytes() {
    // Cure F-2 provenance: the deterministic generator
    // still reproduces the frozen files byte for byte,
    // and every file matches MANIFEST.sha256 (the
    // loader verifies the manifest; here the generator
    // itself is pinned against the frozen bytes).
    let dir = torogao_phase2::corpus::corpus_dir();
    for index in 0..torogao_phase2::corpus::CORPUS_SPECS {
        let frozen = std::fs::read(dir.join(torogao_phase2::corpus::corpus_file_name(index)))
            .expect("frozen corpus file exists");
        assert_eq!(
            frozen,
            torogao_phase2::corpus::corpus_spec_bytes(index),
            "spec {index}: generator output differs from the frozen file"
        );
    }
    let specs = torogao_phase2::corpus::load_corpus_files(&dir)
        .expect("frozen corpus loads and verifies against its manifest");
    assert_eq!(specs.len(), torogao_phase2::corpus::CORPUS_SPECS);
}

#[test]
fn c1_incremental_digest_equals_full_document_hash() {
    // Cure C-1(b): the incremental per-section digest
    // must equal the full canonical hash after every
    // command — the digest definition did not change,
    // only its computation cost. Exercised on the
    // factory-scale document (the falsifier's document)
    // and on a small document through every mutation
    // command, undo, and redo.
    let mut stack = EditorStack::new();
    let factory = torogao_phase2::bench::factory_doc();
    stack.execute(&Command::DocNew(factory.clone())).unwrap();
    assert_eq!(stack.doc_hash(), factory.hash());
    for i in 0..12 {
        let cmd = if i % 2 == 0 {
            Command::WeightsPaint(torogao_phase2::doc::WeightsPaint {
                bone: "bone7".to_string(),
                region: "shoulder".to_string(),
                weight_milli: 600,
            })
        } else {
            Command::GizmoMove(torogao_phase2::doc::GizmoMove {
                region: "hand".to_string(),
                delta_milli: [1, 0, 0],
            })
        };
        stack.execute(&cmd).unwrap();
        assert_eq!(
            stack.doc_hash(),
            stack.document().expect("doc").hash(),
            "after command {i}"
        );
    }

    let doc = torogao_phase2::EditorDoc::parse(
        r#"{"format":"torogao-editor-doc/1","name":"c1","bones":[{"name":"root","parent":null,"len_milli":100},{"name":"arm","parent":"root","len_milli":50}],"vertices":[{"name":"v0","region":"shoulder","pos_milli":[0,0,0],"weights":{"arm":500}}]}"#,
    )
    .expect("doc parses");
    let mut stack = EditorStack::new();
    stack.execute(&Command::DocNew(doc)).unwrap();
    let commands = [
        Command::RigVariant(torogao_phase2::doc::RigVariant {
            suffix: "-v2".to_string(),
            add_bone: Some(torogao_phase2::doc::Bone {
                name: "hand".to_string(),
                parent: Some("arm".to_string()),
                len_milli: 25,
            }),
            scale_bone: Some(torogao_phase2::doc::ScaleBone {
                name: "arm".to_string(),
                len_milli: 60,
            }),
        }),
        Command::CorrectiveAuthor(torogao_phase2::doc::Corrective {
            name: "reach-fix".to_string(),
            pose: "reach-up".to_string(),
            channel: "arm.l".to_string(),
            delta_milli: 12,
        }),
        Command::WeightsPaint(torogao_phase2::doc::WeightsPaint {
            bone: "arm".to_string(),
            region: "shoulder".to_string(),
            weight_milli: 700,
        }),
        Command::GizmoMove(torogao_phase2::doc::GizmoMove {
            region: "shoulder".to_string(),
            delta_milli: [3, 0, 0],
        }),
    ];
    for (i, cmd) in commands.iter().enumerate() {
        stack.execute(cmd).unwrap();
        assert_eq!(
            stack.doc_hash(),
            stack.document().expect("doc").hash(),
            "after mutation {i}"
        );
    }
    for i in 0..commands.len() {
        stack.execute(&Command::Undo).unwrap();
        assert_eq!(
            stack.doc_hash(),
            stack.document().expect("doc").hash(),
            "after undo {i}"
        );
    }
    for i in 0..commands.len() {
        stack.execute(&Command::Redo).unwrap();
        assert_eq!(
            stack.doc_hash(),
            stack.document().expect("doc").hash(),
            "after redo {i}"
        );
    }
}

#[test]
fn c1_delta_undo_redo_round_trip_and_history_bound() {
    // Cure C-1(a): undo applies delta before-images and
    // restores the exact prior document (hash-verified);
    // redo re-executes to the exact later document; the
    // MAX_HISTORY bound now bounds delta records.
    let doc = torogao_phase2::EditorDoc::parse(
        r#"{"format":"torogao-editor-doc/1","name":"c1d","bones":[{"name":"root","parent":null,"len_milli":100}],"vertices":[{"name":"v0","region":"r","pos_milli":[0,0,0],"weights":{}}]}"#,
    )
    .expect("doc parses");
    let initial = doc.hash();
    let mut stack = EditorStack::new();
    stack.execute(&Command::DocNew(doc)).unwrap();
    let paint = Command::WeightsPaint(torogao_phase2::doc::WeightsPaint {
        bone: "root".to_string(),
        region: "r".to_string(),
        weight_milli: 250,
    });
    stack.execute(&paint).unwrap();
    let painted = stack.doc_hash();
    assert_ne!(painted, initial);
    stack.execute(&Command::Undo).unwrap();
    assert_eq!(stack.doc_hash(), initial, "delta undo restores the pre-paint hash");
    stack.execute(&Command::Redo).unwrap();
    assert_eq!(stack.doc_hash(), painted, "redo restores the painted hash");

    // The history bound: after MAX_HISTORY + 10 further
    // mutations, exactly MAX_HISTORY undos are available
    // (the oldest delta records are dropped, by name of
    // the bound).
    for _ in 0..(torogao_phase2::core::MAX_HISTORY + 10) {
        stack.execute(&paint).unwrap();
    }
    let mut undos = 0_usize;
    while stack.execute(&Command::Undo).is_ok() {
        undos += 1;
    }
    assert_eq!(undos, torogao_phase2::core::MAX_HISTORY);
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
