//! Worker D battery: the Sculta-Pipe evaluator driving a
//! `Session` — transaction semantics, the comparison-battery
//! scripts T1/T4, and the battery-derived surface forms
//! (bare selector identifiers, stage `at=`, bare part-name
//! tools, leading-pipe continuations, statement `section()`).

use torogao_model::document::VarValue;
use torogao_model::mesh::check_invariants;
use torogao_model::tx::Session;

fn var_num(session: &Session, key: &str) -> f64 {
    match session.document().var(key) {
        Some(VarValue::Num(v)) => *v,
        other => panic!("var {key} should be a number, got {other:?}"),
    }
}

#[test]
fn t1_plate_script_commits_and_passes_invariants() {
    let mut session = Session::new();
    let report = session
        .eval_script(
            "plate = box(4, 2, 0.4) | bevel(\"top_rim\", 0.06, segs=2) | shell(0.08) | cut(cyl(0.5, 2.0, at=(1, 0, 0)))",
        )
        .expect("T1 plate script should evaluate");
    assert_eq!(report.bound, vec!["plate".to_string()]);
    let plate = session
        .document()
        .part("plate")
        .expect("plate part should exist");
    let invariants = check_invariants(&plate);
    assert!(
        invariants.ok(),
        "plate should pass invariants: {:?}",
        invariants.failures
    );
    assert!(session.observe(Some("plate")).contains("WT=ok"));
    assert_eq!(session.stack().depth(), 1, "one script is one undo step");
}

#[test]
fn t4_tiles_comprehension_merges_twelve_boxes() {
    let mut session = Session::new();
    session
        .eval_script("tiles = box(0.9, 0.9, 0.1, at=[(i % 3, floor(i / 3), 0) for i in range(12)])")
        .expect("T4 tiles script should evaluate");
    let tiles = session
        .document()
        .part("tiles")
        .expect("tiles part should exist");
    assert_eq!(tiles.faces.len(), 12 * 12, "12 boxes of 12 faces, merged");
}

#[test]
fn failing_script_leaves_document_and_stack_unchanged() {
    let mut session = Session::new();
    session.eval_script("a = box(1, 1, 1)").unwrap();
    let depth_before = session.stack().depth();
    let names_before: Vec<String> = session
        .document()
        .part_names()
        .map(|s| s.to_string())
        .collect();
    let result = session.eval_script("b = nosuchfn(1)");
    assert!(result.is_err(), "unknown function must refuse");
    assert_eq!(session.stack().depth(), depth_before);
    let names_after: Vec<String> = session
        .document()
        .part_names()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(names_before, names_after);
    assert!(session.document().part("b").is_none());
}

#[test]
fn failing_script_rolls_back_vars_too() {
    let mut session = Session::new();
    session.eval_script("x = 1").unwrap();
    let result = session.eval_script("x = 2\ny = nosuchfn(3)");
    assert!(result.is_err());
    assert_eq!(var_num(&session, "x"), 1.0);
    assert!(session.document().var("y").is_none());
}

#[test]
fn checkpoint_and_rollback_restore_within_and_across_scripts() {
    // Intra-script: checkpoint before the edit, rollback to it.
    let mut session = Session::new();
    session
        .eval_script("a = box(1, 1, 1)\ncheckpoint(\"c\")\na = box(3, 3, 3)\nrollback(\"c\")")
        .expect("intra-script checkpoint/rollback should evaluate");
    let a = session.document().part("a").unwrap();
    assert!((a.signed_volume() - 1.0).abs() < 1e-9);

    // Across scripts: checkpoint through the Session API, then
    // a rollback() statement in a later script.
    session.checkpoint("snap");
    session.eval_script("a = box(2, 2, 2)").unwrap();
    let a = session.document().part("a").unwrap();
    assert!((a.signed_volume() - 8.0).abs() < 1e-9);
    session.eval_script("rollback(\"snap\")").unwrap();
    let a = session.document().part("a").unwrap();
    assert!((a.signed_volume() - 1.0).abs() < 1e-9);
}

#[test]
fn rand_is_stable_across_sessions_and_in_unit_interval() {
    let mut s1 = Session::new();
    let mut s2 = Session::new();
    s1.eval_script("r = rand(3, 7)").unwrap();
    s2.eval_script("r = rand(3, 7)").unwrap();
    let (v1, v2) = (var_num(&s1, "r"), var_num(&s2, "r"));
    assert_eq!(v1, v2, "rand is stateless and deterministic");
    assert!((0.0..1.0).contains(&v1), "rand lands in [0, 1): {v1}");
}

#[test]
fn scalar_math_uses_floor_semantics() {
    let mut session = Session::new();
    session.eval_script("x = -7 // 2\ny = -1 % 3").unwrap();
    assert_eq!(var_num(&session, "x"), -4.0);
    assert_eq!(var_num(&session, "y"), 2.0);
}

#[test]
fn bare_selector_identifiers_and_leading_pipe_continuation() {
    let mut session = Session::new();
    // A statement continued onto leading-pipe lines (the
    // flange battery's layout), with bareword selectors.
    session
        .eval_script("p = box(0.1, 0.1, 0.02)\n  | extrude(top, 0.01)\n  | shell(0.004)")
        .expect("bare selector + leading-pipe continuation should evaluate");
    let p = session.document().part("p").unwrap();
    assert!(check_invariants(&p).ok());
}

#[test]
fn bare_bevel_selector_reaches_the_bevel_op() {
    // The battery's form: bevel(all, 0.004, segs=2) with a
    // bareword edge selector. Acceptance here means the
    // bareword was taken as the selector (not refused as an
    // unknown identifier) and the call reached ops::bevel.
    // NOTE: ops::bevel currently refuses its own result on a
    // plain box (invariant failures reproduced against the
    // ops API directly — a Worker A defect, not a DSL one);
    // when that is fixed this test takes the Ok arm.
    let mut session = Session::new();
    match session.eval_script("q = box(0.1, 0.1, 0.02) | bevel(all, 0.004, segs=2)") {
        Ok(_) => {
            let q = session.document().part("q").unwrap();
            assert!(check_invariants(&q).ok());
        }
        Err(e) => {
            let msg = format!("{e}");
            assert!(
                msg.contains("bevel") && !msg.contains("unknown identifier"),
                "bareword bevel should reach the bevel op, got: {msg}"
            );
        }
    }
}

#[test]
fn bare_face_selector_and_mat_pipe_stage() {
    let mut session = Session::new();
    session
        .eval_script(
            "f = box(0.2, 0.2, 0.01) | extrude(top, 0.01) | mat(\"steel\", color=(0.5, 0.5, 0.55), metallic=0.9, roughness=0.35)",
        )
        .expect("bare face selector + mat stage should evaluate");
    let f = session.document().part("f").unwrap();
    assert_eq!(f.materials.len(), 1);
    assert_eq!(f.materials[0].name, "steel");
    assert!(f.faces.iter().all(|face| face.mat == Some(0)));
}

#[test]
fn add_accepts_bare_part_names() {
    let mut session = Session::new();
    session
        .eval_script(
            "leg_l = box(0.1, 0.1, 0.5, at=(-0.2, 0, 0))\nleg_r = box(0.1, 0.1, 0.5, at=(0.2, 0, 0))\nbody = box(0.5, 0.3, 0.4, at=(0, 0, 0.45))\nrobot = leg_l | add(leg_r) | add(body)",
        )
        .expect("add() with bare part names should evaluate");
    let robot = session.document().part("robot").unwrap();
    assert!(check_invariants(&robot).ok());
}

#[test]
fn cut_stage_at_list_places_the_tool_centre_per_point() {
    let mut session = Session::new();
    session
        .eval_script(
            "bar = box(4, 2, 0.2) | cut(cyl(0.25, 1), at=[(-1.4, -0.5, 0), (1.4, 0.5, 0)])",
        )
        .expect("cut with at=[...] placements should evaluate");
    let bar = session.document().part("bar").unwrap();
    assert!(check_invariants(&bar).ok());
    // Two holes through a 4x2x0.2 plate: volume strictly less
    // than the uncut plate's 1.6.
    assert!(bar.signed_volume() < 1.6 - 0.05);
}

#[test]
fn at_places_the_primitive_centre() {
    let mut session = Session::new();
    session
        .eval_script("pin = cyl(0.04, 0.095, at=(0, 0, 0.0475))")
        .unwrap();
    let pin = session.document().part("pin").unwrap();
    let min_z = pin.verts.iter().map(|v| v[2]).fold(f64::INFINITY, f64::min);
    let max_z = pin
        .verts
        .iter()
        .map(|v| v[2])
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        min_z.abs() < 1e-9,
        "centre placement: base at 0, got {min_z}"
    );
    assert!((max_z - 0.095).abs() < 1e-9, "top at h, got {max_z}");
}

#[test]
fn bare_section_statement_appends_an_observation() {
    let mut session = Session::new();
    let report = session
        .eval_script("flange = cyl(0.5, 0.1)\nsection(flange, 0.0)")
        .expect("section statement should evaluate");
    assert!(
        report
            .observations
            .iter()
            .any(|line| line.starts_with("section:flange")),
        "report should carry the section observation: {:?}",
        report.observations
    );
    // In expression position, section returns the sliver mesh.
    session
        .eval_script("sec = section(flange, 0.0)")
        .expect("section in expression position should evaluate");
    let sec = session.document().part("sec").unwrap();
    assert!(check_invariants(&sec).ok());
}

#[test]
fn revolve_profile_of_tuples_closes() {
    let mut session = Session::new();
    session
        .eval_script(
            "vase = revolve([(0.0, 0.0), (0.034, 0.0), (0.04, 0.05), (0.02, 0.1), (0.0, 0.1)], segs=48)",
        )
        .expect("revolve over tuple profile should evaluate");
    let vase = session.document().part("vase").unwrap();
    assert!(check_invariants(&vase).ok());
}

#[test]
fn undo_statement_and_del_and_units() {
    let mut session = Session::new();
    session.eval_script("a = box(1, 1, 1)").unwrap();
    session.eval_script("undo()").unwrap();
    assert!(
        session.document().part("a").is_none(),
        "undo removes the bind"
    );
    session
        .eval_script("units(\"mm\")\nb = box(10, 10, 10)")
        .unwrap();
    assert_eq!(session.unit_symbol(), "mm");
    session.eval_script("del(\"b\")").unwrap();
    assert!(session.document().part("b").is_none());
}

#[test]
fn macros_and_string_concat() {
    let mut session = Session::new();
    session
        .eval_script(
            "def post(r, h = 0.5) = cyl(r, h)\nname = \"tile_\" + 3\np = post(0.1) | move(1, 0, 0)",
        )
        .expect("macro definition and use should evaluate");
    assert!(session.document().part("p").is_some());
    match session.document().var("name") {
        Some(VarValue::Str(s)) => assert_eq!(s, "tile_3"),
        other => panic!("name should be the joined string, got {other:?}"),
    }
}
