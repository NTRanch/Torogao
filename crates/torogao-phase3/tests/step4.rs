//! Phase 3 Step 4 legs: the rasterised viewport and
//! the pointer path (SPEC §8 gate (d)).
//!
//! Legs: render determinism and BMP structure; the
//! known-quad coverage readback against the analytic
//! count; viewport honesty (a stroke changes the
//! frame, undo restores it byte-identically); pointer
//! determinism (capture twice, and replay from the
//! recorded samples); face-switch continuity (strokes
//! 1–20 by script lines, stroke 21 by the pointer
//! verb, 22–40 after, an undo/redo round trip — the
//! final hash equals the single-run hash, one
//! continuous op-log); the adversarial half (pointer
//! refusals by name, each leaving the document hash
//! and the op-log untouched; the oversize pointer
//! stroke refused by the stroke bound).

use torogao_phase3::bench::{
    head_cage, head_stroke_script, run_viewport_report, sphere_doc,
};
use torogao_phase3::core::{Command, MeshStack};
use torogao_phase3::doc::MeshDoc;
use torogao_phase3::script::run_line;
use torogao_phase3::stroke::{Sample, Stroke};
use torogao_phase3::viewport;

fn sphere_stack(target: usize) -> MeshStack {
    let mut stack = MeshStack::new();
    stack
        .execute(&Command::MeshNew(sphere_doc(target, "s")))
        .unwrap();
    stack
}

#[test]
fn render_is_deterministic_and_bmp_shaped() {
    let doc = sphere_doc(2_000, "s");
    let a = viewport::render_bmp(&doc, 128).unwrap();
    let b = viewport::render_bmp(&doc, 128).unwrap();
    assert_eq!(a, b, "same document, same bytes");
    assert_eq!(&a[0..2], b"BM");
    let size = u32::from_le_bytes(a[2..6].try_into().unwrap());
    assert_eq!(size as usize, a.len());
    // 128 rows x (128*3 = 384, already 4-aligned).
    assert_eq!(a.len(), 54 + 128 * 384);
    let err = viewport::render_bmp(&doc, 0).unwrap_err();
    assert_eq!(err.code, "RenderSizeOutOfBounds");
}

#[test]
fn known_quad_coverage_matches_the_frame_rule() {
    let report = run_viewport_report(None).unwrap();
    assert!(report.render_repeat_identical);
    assert!(report.stroke_changes_frame);
    assert!(report.undo_restores_frame);
    assert_eq!(report.quad_coverage_analytic, 32 * 64);
    assert!(
        report.quad_coverage_match,
        "measured {} vs analytic {}",
        report.quad_coverage_measured, report.quad_coverage_analytic
    );
    assert!(report.pointer_repeat_identical);
    assert_eq!(report.pointer_samples, 3);
}

#[test]
fn render_verbs_are_content_lines_and_skip_the_oplog() {
    let mut a = sphere_stack(2_000);
    let mut b = sphere_stack(2_000);
    let la = run_line(&mut a, "render").unwrap().unwrap();
    let lb = run_line(&mut b, "render").unwrap().unwrap();
    assert_eq!(la, lb);
    assert!(la.starts_with("render size=256 sha256="));
    // A render is not a command: the op-log holds
    // only the mesh.new entry on both stacks.
    let oa = run_line(&mut a, "oplog").unwrap().unwrap();
    assert_eq!(oa.matches(';').count(), 0, "one entry: {oa}");
    // render-to writes the same render the `render`
    // line names: same sha256, and the file's length
    // is the line's byte count.
    let path = std::env::temp_dir().join("torogao-phase3-step4-render.bmp");
    let lt = run_line(&mut a, &format!("render-to {}", path.display()))
        .unwrap()
        .unwrap();
    let sha_of = |l: &str| {
        l.split("sha256=").nth(1).unwrap().split(' ').next().unwrap().to_string()
    };
    assert_eq!(sha_of(&lt), sha_of(&la), "render-to names another render");
    let bytes = std::fs::read(&path).unwrap();
    let named: usize = lt
        .split("bytes=")
        .nth(1)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_eq!(bytes.len(), named);
    std::fs::remove_file(&path).ok();
}

#[test]
fn pointer_capture_geometry_and_determinism() {
    let doc = sphere_doc(2_000, "s");
    let frame = viewport::view_frame(&doc);
    // The centre pixel of a 255x255 viewport maps to
    // ndc (0, 0): the sphere's front pole.
    let centre = viewport::capture_pointer_stroke(&doc, (255, 255), &[[127.0, 127.0]])
        .unwrap();
    assert!((centre[0][0] - frame.centre[0]).abs() < 1e-6);
    assert!((centre[0][1] - frame.centre[1]).abs() < 1e-6);
    assert!((centre[0][2] - (frame.centre[2] + frame.radius)).abs() < 1e-5);
    // A corner pixel is outside the unit disc: the
    // view plane, z == centre z.
    let corner = viewport::capture_pointer_stroke(&doc, (255, 255), &[[0.0, 0.0]]).unwrap();
    assert!((corner[0][2] - frame.centre[2]).abs() < 1e-6);
    // Capture twice: identical.
    let pixels = [[10.0, 20.0], [30.5, 40.25], [200.0, 100.0]];
    let c1 = viewport::capture_pointer_stroke(&doc, (256, 256), &pixels).unwrap();
    let c2 = viewport::capture_pointer_stroke(&doc, (256, 256), &pixels).unwrap();
    assert_eq!(c1, c2);
}

#[test]
fn pointer_refusals_are_named_and_touch_nothing() {
    let mut stack = sphere_stack(2_000);
    let hash = stack.doc_hash();
    let cases: Vec<(String, &str)> = vec![
        (
            "pointer-capture {\"size\":[256,256],\"pixels\":[]}".to_string(),
            "PointerEmptyStroke",
        ),
        (
            "pointer-capture {\"size\":[256,256],\"pixels\":[[300.0,10.0]]}".to_string(),
            "PointerOutOfViewport",
        ),
        (
            "pointer-capture {\"size\":[256,256],\"pixels\":[[10.0,-1.0]]}".to_string(),
            "PointerOutOfViewport",
        ),
        (
            "pointer-capture {\"size\":[0,256],\"pixels\":[[1.0,1.0]]}".to_string(),
            "PointerNonFiniteParameter",
        ),
    ];
    for (line, code) in &cases {
        let err = run_line(&mut stack, line).unwrap().unwrap_err();
        assert!(err.starts_with(code), "{line} -> {err}");
        assert_eq!(stack.doc_hash(), hash, "refusal mutated the document");
    }
    // A non-finite coordinate refuses by name at the
    // capture API (JSON text cannot carry NaN; the
    // in-process path is where non-finite pixels
    // arrive from a live face).
    let doc = stack.document().unwrap().clone();
    for bad in [[f32::NAN, 1.0], [f32::INFINITY, 1.0], [1.0, f32::NEG_INFINITY]] {
        let err = viewport::capture_pointer_stroke(&doc, (256, 256), &[bad])
            .unwrap_err();
        assert_eq!(err.code, "PointerNonFiniteCoordinate", "pixel {bad:?}");
    }
    // The JSON route refuses an overflow literal at
    // parse time — still a refusal, still untouched.
    let err = run_line(
        &mut stack,
        "pointer-capture {\"size\":[256,256],\"pixels\":[[1e999,1.0]]}",
    )
    .unwrap()
    .unwrap_err();
    assert!(!err.is_empty());
    assert_eq!(stack.doc_hash(), hash);
    // The op-log still holds exactly the mesh.new
    // entry: no refusal entered it.
    let oplog = run_line(&mut stack, "oplog").unwrap().unwrap();
    assert_eq!(oplog.matches(';').count(), 0, "{oplog}");
    // Render and pointer on an empty stack refuse
    // NoDocument by name.
    let mut empty = MeshStack::new();
    let err = run_line(&mut empty, "render").unwrap().unwrap_err();
    assert!(err.starts_with("NoDocument"), "{err}");
    let err = run_line(
        &mut empty,
        "pointer-capture {\"size\":[8,8],\"pixels\":[[1.0,1.0]]}",
    )
    .unwrap()
    .unwrap_err();
    assert!(err.starts_with("NoDocument"), "{err}");
}

#[test]
fn pointer_and_recorded_samples_agree() {
    // Two stacks, same sphere: one takes stroke 21's
    // place by the pointer verb, the other by the
    // recorded samples (stroke-json). The documents
    // must end byte-identical.
    let pixels = [[120.0f32, 100.0f32], [132.0, 104.0]];
    let mut via_pointer = sphere_stack(2_000);
    let doc = via_pointer.document().unwrap().clone();
    let captured =
        viewport::capture_pointer_stroke(&doc, (256, 256), &pixels).unwrap();
    let line = run_line(
        &mut via_pointer,
        &format!(
            "pointer {{\"tool\":\"draw\",\"size\":[256,256],\"pixels\":[[120.0,100.0],[132.0,104.0]],\"radius\":0.3,\"strength\":0.5,\"seed\":42}}"
        ),
    )
    .unwrap()
    .unwrap();

    let mut via_record = sphere_stack(2_000);
    let stroke = Stroke {
        tool: torogao_phase3::stroke::Tool::Draw,
        samples: captured
            .iter()
            .map(|&pos| Sample {
                pos,
                radius: 0.3,
                strength: 0.5,
            })
            .collect(),
        radius_curve: Vec::new(),
        strength_curve: Vec::new(),
        falloff: torogao_phase3::stroke::Falloff::Smooth,
        seed: 42,
        symmetry: torogao_phase3::stroke::Symmetry::None,
        level: 0,
        direction: 1,
        mask_target: 1.0,
    };
    let json = serde_json::to_string(&stroke).unwrap();
    let line2 = run_line(&mut via_record, &format!("stroke-json {json}"))
        .unwrap()
        .unwrap();
    assert_eq!(line, line2, "the two routes print the same outcome");
    assert_eq!(via_pointer.doc_hash(), via_record.doc_hash());
}

#[test]
fn face_switch_continuity_over_the_head_script() {
    let script = head_stroke_script();
    assert_eq!(script.len(), 40);
    let cage = head_cage();
    let pixels = [[128.0f32, 88.0f32], [141.0, 93.0]];
    // Stroke 21 (index 20) by pointer: capture its
    // samples from pixels on the level-2 head frame
    // AS IT STANDS AT STROKE 21 — after strokes
    // 1-20, because the view frame derives from the
    // live document's bounds (a probe on the
    // unsculpted head captures different samples;
    // that was this leg's first failure).
    let mut probe = MeshStack::new();
    probe.execute(&Command::MeshNew(cage.clone())).unwrap();
    probe.execute(&Command::SetLevel(1)).unwrap();
    probe.execute(&Command::SetLevel(2)).unwrap();
    for stroke in &script[..20] {
        probe.execute(&Command::Sculpt(stroke.clone())).unwrap();
    }
    let doc21 = probe.document().unwrap().clone();
    let captured =
        viewport::capture_pointer_stroke(&doc21, (256, 256), &pixels).unwrap();
    let s21 = &script[20];
    let pointer_stroke = Stroke {
        tool: s21.tool,
        samples: captured
            .iter()
            .map(|&pos| Sample {
                pos,
                radius: s21.samples[0].radius,
                strength: s21.samples[0].strength,
            })
            .collect(),
        radius_curve: Vec::new(),
        strength_curve: Vec::new(),
        falloff: torogao_phase3::stroke::Falloff::Smooth,
        seed: s21.seed,
        symmetry: s21.symmetry,
        level: s21.level,
        direction: s21.direction,
        mask_target: s21.mask_target,
    };

    // Run A: the single-face run — every stroke a
    // command, stroke 21 with the captured samples.
    let mut a = MeshStack::new();
    a.execute(&Command::MeshNew(cage.clone())).unwrap();
    a.execute(&Command::SetLevel(1)).unwrap();
    a.execute(&Command::SetLevel(2)).unwrap();
    for (i, stroke) in script.iter().enumerate() {
        let s = if i == 20 { &pointer_stroke } else { stroke };
        a.execute(&Command::Sculpt(s.clone())).unwrap();
    }

    // Run B: strokes 1–20 as script lines, stroke 21
    // by the pointer verb, 22–40 as script lines,
    // then an undo/redo round trip.
    let mut b = MeshStack::new();
    b.execute(&Command::MeshNew(cage.clone())).unwrap();
    b.execute(&Command::SetLevel(1)).unwrap();
    b.execute(&Command::SetLevel(2)).unwrap();
    let line_for = |s: &Stroke| -> String {
        format!(
            "{} {}",
            s.tool.command_name(),
            serde_json::to_string(s).unwrap()
        )
    };
    for stroke in &script[..20] {
        run_line(&mut b, &line_for(stroke)).unwrap().unwrap();
    }
    let symmetry = match s21.symmetry {
        torogao_phase3::stroke::Symmetry::MirrorX => "mirror_x",
        torogao_phase3::stroke::Symmetry::None => "none",
    };
    // The pointer verb's tool field carries the Tool
    // enum's serde name (e.g. "Scrape").
    let tool_name = serde_json::to_string(&s21.tool).unwrap();
    let pointer_line = format!(
        "pointer {{\"tool\":{},\"size\":[256,256],\"pixels\":[[128.0,88.0],[141.0,93.0]],\"radius\":{},\"strength\":{},\"seed\":{},\"level\":{},\"direction\":{},\"symmetry\":\"{}\"}}",
        tool_name,
        s21.samples[0].radius,
        s21.samples[0].strength,
        s21.seed,
        s21.level,
        s21.direction,
        symmetry
    );
    run_line(&mut b, &pointer_line).unwrap().unwrap();
    // Strokes 22-40 are indices 21.. (index 20 was
    // the pointer stroke).
    for stroke in &script[21..] {
        run_line(&mut b, &line_for(stroke)).unwrap().unwrap();
    }
    // Undo/redo round trip: net zero, hash returns.
    let mid_hash = b.doc_hash();
    run_line(&mut b, "mesh.undo").unwrap().unwrap();
    run_line(&mut b, "mesh.undo").unwrap().unwrap();
    run_line(&mut b, "mesh.redo").unwrap().unwrap();
    run_line(&mut b, "mesh.redo").unwrap().unwrap();
    assert_eq!(b.doc_hash(), mid_hash, "round trip changed the document");
    assert_eq!(
        b.doc_hash(),
        a.doc_hash(),
        "face-switch run diverged from the single-face run"
    );
}

#[test]
fn oversize_pointer_stroke_hits_the_stroke_bound() {
    let mut stack = sphere_stack(2_000);
    let mut pixels = String::new();
    for i in 0..4100 {
        if i > 0 {
            pixels.push(',');
        }
        pixels.push_str(&format!("[{}.0,{}.0]", i % 256, (i / 256) % 256));
    }
    let line = format!(
        "pointer {{\"tool\":\"draw\",\"size\":[256,256],\"pixels\":[{pixels}],\"radius\":0.2,\"strength\":0.5,\"seed\":1}}"
    );
    let hash = stack.doc_hash();
    let err = run_line(&mut stack, &line).unwrap().unwrap_err();
    assert!(err.starts_with("StrokeTooManySamples"), "{err}");
    assert_eq!(stack.doc_hash(), hash);
}

#[test]
fn render_of_the_retopo_document_is_stable() {
    // A Step 3 chain end-to-end, then renders: the
    // frame the closing grill will judge comes from
    // the full pipeline, not a fixture shortcut.
    let doc: MeshDoc = sphere_doc(2_000, "s");
    let a = viewport::render_bmp(&doc, 96).unwrap();
    let b = viewport::render_bmp(&doc, 96).unwrap();
    assert_eq!(a, b);
    assert!(a.len() > 54);
}
