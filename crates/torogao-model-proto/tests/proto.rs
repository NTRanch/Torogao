//! Gate battery for the two prototype mechanisms.
//! Half validation (the mechanisms do what they claim), half
//! adversarial (failure leaves no trace; empty selections and
//! unknown names refuse by name).

use std::sync::Arc;

use torogao_model_proto::mesh::check_invariants;
use torogao_model_proto::selector::{
    EdgeClass, FaceDir, Selector, SelectorError, resolve_edges, resolve_faces,
};
use torogao_model_proto::{Mesh, Pipe, Session, Source, Stage, TxError};

fn box_mesh() -> Mesh {
    Mesh::box_at([2.0, 2.0, 2.0], [0.0, 0.0, 0.0])
}

fn box_pipe(target: &str) -> Pipe {
    Pipe {
        target: target.to_string(),
        source: Source::NewBox {
            size: [2.0, 2.0, 2.0],
        },
        stages: vec![],
    }
}

// ---------- selectors: validation ----------

#[test]
fn top_of_box_resolves_exactly_the_top_faces() {
    let mesh = box_mesh();
    let faces = resolve_faces(&mesh, &Selector::Faces(FaceDir::Top)).unwrap();
    assert_eq!(faces.len(), 2);
    for fi in &faces {
        let n = mesh.face_normal(*fi);
        assert!(n[2] > 0.0 && n[0].abs() < 1e-9 && n[1].abs() < 1e-9);
    }
    let sides = resolve_faces(&mesh, &Selector::Faces(FaceDir::Sides)).unwrap();
    assert_eq!(sides.len(), 8);
}

#[test]
fn top_rim_of_box_is_four_edges() {
    let mesh = box_mesh();
    let edges = resolve_edges(&mesh, &Selector::Edges(EdgeClass::TopRim)).unwrap();
    assert_eq!(edges.len(), 4);
    for (a, b) in &edges {
        assert_eq!(mesh.verts[*a as usize][2], 1.0);
        assert_eq!(mesh.verts[*b as usize][2], 1.0);
    }
    let sharp = resolve_edges(&mesh, &Selector::Edges(EdgeClass::Sharp { degrees: 30.0 })).unwrap();
    assert_eq!(sharp.len(), 12);
}

#[test]
fn extrude_propagates_the_wall_tag() {
    let mut session = Session::new();
    session.run_pipe(&box_pipe("plate")).unwrap();
    session
        .run_pipe(&Pipe {
            target: "plate".to_string(),
            source: Source::Part("plate".to_string()),
            stages: vec![Stage::Extrude {
                selector: Selector::Faces(FaceDir::Top),
                distance: 0.5,
            }],
        })
        .unwrap();
    let part = session.document().part("plate").unwrap();
    let walls = resolve_faces(&part, &Selector::Tagged("wall".to_string())).unwrap();
    assert_eq!(walls.len(), 8, "4 boundary edges x 2 wall triangles");
    let top = resolve_faces(&part, &Selector::Faces(FaceDir::Top)).unwrap();
    for fi in &top {
        assert_eq!(part.face_centroid(*fi)[2], 1.5, "cap rose by the distance");
    }
    assert!(check_invariants(&part).ok());
}

// ---------- selectors: adversarial ----------

#[test]
fn empty_selection_refuses_by_name() {
    let mesh = box_mesh();
    let err =
        resolve_edges(&mesh, &Selector::Edges(EdgeClass::Sharp { degrees: 170.0 })).unwrap_err();
    match &err {
        SelectorError::EmptySelection { selector } => {
            assert!(
                selector.contains("Sharp"),
                "refusal names the selector: {selector}"
            );
        }
        other => panic!("expected EmptySelection, got {other:?}"),
    }
    let err = resolve_faces(&mesh, &Selector::Tagged("no-such-tag".to_string())).unwrap_err();
    assert!(matches!(err, SelectorError::EmptySelection { .. }));
}

#[test]
fn wrong_kind_selector_is_refused() {
    let mesh = box_mesh();
    let err = resolve_faces(&mesh, &Selector::Edges(EdgeClass::All)).unwrap_err();
    assert!(matches!(err, SelectorError::WrongKind { .. }));
}

// ---------- transactions: validation ----------

#[test]
fn a_committed_pipe_is_exactly_one_undo_step() {
    let mut session = Session::new();
    session.run_pipe(&box_pipe("a")).unwrap();
    let first = session.document().part("a").unwrap();
    session
        .run_pipe(&Pipe {
            target: "a".to_string(),
            source: Source::Part("a".to_string()),
            stages: vec![Stage::Translate {
                delta: [1.0, 0.0, 0.0],
            }],
        })
        .unwrap();
    assert_eq!(
        session.stack().depth(),
        2,
        "one entry per pipe, not per stage"
    );
    let moved = session.document().part("a").unwrap();
    assert!(!Arc::ptr_eq(&first, &moved));
    assert!(session.undo());
    let restored = session.document().part("a").unwrap();
    assert!(
        Arc::ptr_eq(&first, &restored),
        "undo restores the exact prior value, not a recompute"
    );
    assert!(session.redo());
    let redone = session.document().part("a").unwrap();
    assert!(
        Arc::ptr_eq(&moved, &redone),
        "redo reproduces the committed value"
    );
}

#[test]
fn checkpoint_restore_is_a_visible_undoable_command() {
    let mut session = Session::new();
    session.run_pipe(&box_pipe("a")).unwrap();
    let original = session.document().part("a").unwrap();
    session.checkpoint("v1");
    session.set_scalar("roughness", 0.5);
    session
        .run_pipe(&Pipe {
            target: "a".to_string(),
            source: Source::Part("a".to_string()),
            stages: vec![Stage::Translate {
                delta: [0.0, 0.0, 3.0],
            }],
        })
        .unwrap();
    session.restore_checkpoint("v1").unwrap();
    assert!(Arc::ptr_eq(
        &original,
        &session.document().part("a").unwrap()
    ));
    assert_eq!(session.document().scalar("roughness"), None);
    let names = session.stack().names();
    assert!(
        names.iter().any(|n| n == "restore-checkpoint:v1"),
        "the restore is on the stack: {names:?}"
    );
    assert!(session.undo(), "the restore itself undoes");
    assert_eq!(session.document().scalar("roughness"), Some(0.5));
}

// ---------- transactions: adversarial ----------

#[test]
fn a_pipe_failing_midway_leaves_zero_partial_mutations() {
    let mut session = Session::new();
    session.run_pipe(&box_pipe("a")).unwrap();
    let before = session.document().part("a").unwrap();
    let depth_before = session.stack().depth();
    let err = session
        .run_pipe(&Pipe {
            target: "a".to_string(),
            source: Source::Part("a".to_string()),
            stages: vec![
                Stage::Translate {
                    delta: [5.0, 0.0, 0.0],
                },
                // Second extrusion asks for a tag nothing carries:
                // the selector matches nothing and must abort the
                // whole pipe, including the translate before it.
                Stage::Extrude {
                    selector: Selector::Tagged("never-applied".to_string()),
                    distance: 1.0,
                },
            ],
        })
        .unwrap_err();
    match &err {
        TxError::Stage { index, .. } => assert_eq!(*index, 1),
        other => panic!("expected a stage failure, got {other:?}"),
    }
    let after = session.document().part("a").unwrap();
    assert!(
        Arc::ptr_eq(&before, &after),
        "the document still holds the same value, not a reconstruction"
    );
    assert_eq!(
        session.stack().depth(),
        depth_before,
        "nothing was recorded"
    );
}

#[test]
fn the_invariant_gate_refuses_a_degenerate_commit() {
    let mut session = Session::new();
    let err = session
        .run_pipe(&Pipe {
            target: "flat".to_string(),
            source: Source::NewBox {
                size: [2.0, 2.0, 2.0],
            },
            stages: vec![Stage::Scale {
                factor: [1.0, 1.0, 0.0],
            }],
        })
        .unwrap_err();
    assert!(matches!(err, TxError::Invariant { .. }), "got {err:?}");
    assert!(session.document().part("flat").is_none());
    assert_eq!(session.stack().depth(), 0);

    // The same pipe commits in a non-strict session: strict is
    // a gate, not a property of the operation.
    let mut lax = Session::non_strict();
    lax.run_pipe(&Pipe {
        target: "flat".to_string(),
        source: Source::NewBox {
            size: [2.0, 2.0, 2.0],
        },
        stages: vec![Stage::Scale {
            factor: [1.0, 1.0, 0.0],
        }],
    })
    .unwrap();
    assert!(lax.document().part("flat").is_some());
}

#[test]
fn unknown_part_and_unknown_checkpoint_refuse_by_name() {
    let mut session = Session::new();
    let err = session
        .run_pipe(&Pipe {
            target: "b".to_string(),
            source: Source::Part("ghost".to_string()),
            stages: vec![],
        })
        .unwrap_err();
    assert!(matches!(err, TxError::UnknownPart { .. }));
    let err = session.restore_checkpoint("never-set").unwrap_err();
    match &err {
        TxError::UnknownCheckpoint { tag } => assert_eq!(tag, "never-set"),
        other => panic!("expected UnknownCheckpoint, got {other:?}"),
    }
}
