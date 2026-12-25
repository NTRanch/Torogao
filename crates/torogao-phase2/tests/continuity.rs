//! Cross-process op-log continuity (Phase 2 item,
//! Phase 1 residual 5): an op-log written by one
//! process invocation must be resumable — and its
//! commands undoable — by a second, separate process
//! invocation. Proven here with two (then three) real
//! process invocations of the CLI face, plus the
//! library-level resume the faces share.

use std::process::Command;

use torogao_phase2::core::{Command as EditorCommand, EditorStack};
use torogao_phase2::doc::EditorDoc;

fn base_doc() -> String {
    let doc = serde_json::json!({
        "format": "torogao-editor-doc/1",
        "name": "continuity-base",
        "bones": [
            {"name": "root", "parent": null, "len_milli": 1000},
            {"name": "spine", "parent": "root", "len_milli": 500}
        ],
        "vertices": [
            {"name": "v1", "region": "torso", "pos_milli": [0, 0, 0],
             "weights": {"spine": 1000}}
        ],
        "correctives": [],
        "ik": []
    });
    serde_json::to_string(&doc).unwrap()
}

fn run_cli(args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_torogao-phase2-cli"))
        .args(args)
        .output()
        .expect("cli runs");
    assert!(
        output.status.success(),
        "cli {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("utf-8")
}

#[test]
fn second_process_resumes_and_undoes_first_process_work() {
    let dir =
        std::env::temp_dir().join(format!("torogao-phase2-continuity-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let oplog = dir.join("session.oplog");
    let oplog = oplog.to_str().expect("utf-8 path");

    // Process 1: create the document and paint.
    let script1 = dir.join("p1.script");
    std::fs::write(
        &script1,
        format!(
            "doc.new {}\nweights.paint {{\"bone\":\"spine\",\"region\":\"torso\",\"weight_milli\":250}}\ndoc.export\n",
            base_doc()
        ),
    )
    .expect("write script 1");
    let out1 = run_cli(&["run-script", script1.to_str().unwrap(), "--oplog", oplog]);
    let painted_hash = out1
        .lines()
        .last()
        .and_then(|l| l.strip_prefix("doc.export "))
        .expect("export line")
        .to_string();
    assert!(std::path::Path::new(oplog).exists(), "op-log was written");

    // Process 2 (separate invocation): resume the
    // session and UNDO process 1's paint, then export.
    // The export must equal the document process 1 had
    // right after doc.new — computed independently here
    // through the library.
    let script2 = dir.join("p2.script");
    std::fs::write(&script2, "doc.undo\ndoc.export\n").expect("write script 2");
    let out2 = run_cli(&["run-script", script2.to_str().unwrap(), "--oplog", oplog]);
    let undone_hash = out2
        .lines()
        .last()
        .and_then(|l| l.strip_prefix("doc.export "))
        .expect("export line")
        .to_string();

    let mut stack = EditorStack::new();
    let doc = EditorDoc::parse(&base_doc()).expect("base doc parses");
    stack.execute(&EditorCommand::DocNew(doc)).expect("doc.new");
    let expected_hash = stack.document().expect("doc").hash();
    assert_eq!(undone_hash, expected_hash);
    assert_ne!(painted_hash, undone_hash);

    // Process 3: show-oplog resumes again — the op-log
    // now records doc.new, weights.paint, doc.undo,
    // doc.export, doc.export and the resumed stack's
    // export digest is the undone document's.
    let out3 = run_cli(&["show-oplog", oplog]);
    assert!(out3.contains("doc.undo"), "op-log: {out3}");
    assert!(out3.contains(&format!("doc.export {undone_hash}")));
}

#[test]
fn library_resume_replays_to_identical_document_and_can_undo() {
    let mut writer = EditorStack::new();
    let doc = EditorDoc::parse(&base_doc()).expect("base doc parses");
    writer.execute(&EditorCommand::DocNew(doc)).unwrap();
    let text = writer.op_log_text();

    let mut resumed = EditorStack::resume(&text).expect("resume");
    assert_eq!(resumed.document(), writer.document());
    assert_eq!(resumed.op_log(), writer.op_log());
    // Undo in the resumed stack reaches the pre-doc.new
    // state (no document), then refuses by name.
    resumed.execute(&EditorCommand::Undo).unwrap();
    assert!(resumed.document().is_none());
    let err = resumed.execute(&EditorCommand::Undo).unwrap_err();
    assert!(err.to_string().contains("NothingToUndo"), "{err}");
}

#[test]
fn undo_redo_round_trip_and_refusals_by_name() {
    let mut stack = EditorStack::new();
    // Every document command refuses by name before
    // doc.new.
    let err = stack.execute(&EditorCommand::Export).unwrap_err();
    assert!(err.to_string().contains("NoDocument"), "{err}");

    let doc = EditorDoc::parse(&base_doc()).expect("base doc parses");
    stack.execute(&EditorCommand::DocNew(doc.clone())).unwrap();
    let h_new = stack.document().unwrap().hash();
    stack
        .execute(&EditorCommand::WeightsPaint(
            torogao_phase2::doc::WeightsPaint {
                bone: "spine".to_string(),
                region: "torso".to_string(),
                weight_milli: 250,
            },
        ))
        .unwrap();
    let h_paint = stack.document().unwrap().hash();
    assert_ne!(h_new, h_paint);
    stack.execute(&EditorCommand::Undo).unwrap();
    assert_eq!(stack.document().unwrap().hash(), h_new);
    stack.execute(&EditorCommand::Redo).unwrap();
    assert_eq!(stack.document().unwrap().hash(), h_paint);
    // A fresh mutation clears redo.
    stack.execute(&EditorCommand::Undo).unwrap();
    stack
        .execute(&EditorCommand::GizmoMove(torogao_phase2::doc::GizmoMove {
            region: "torso".to_string(),
            delta_milli: [3, 0, 0],
        }))
        .unwrap();
    let err = stack.execute(&EditorCommand::Redo).unwrap_err();
    assert!(err.to_string().contains("NothingToRedo"), "{err}");
}
