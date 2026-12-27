//! Step 2 gates — the multiresolution stack (SPEC §4,
//! §9 step 2), half validation / half adversarial
//! (DESIGN §11.5): split determinism, attribute
//! correspondence with zero orphans (counted), level
//! isolation under stroke and undo, the per-level
//! incremental digest (incremental == cold after every
//! command, including set_level and cross-level
//! sequences), all seven brushes at a built level, and
//! the named refusals (set_level past the bound,
//! strokes at unbuilt levels, strokes at a built but
//! inactive level, determinism attacks across level
//! switches).

use torogao_phase3::bench::{run_multires_replay, run_split_determinism, sphere_doc};
use torogao_phase3::core::{CAPABILITIES, Command, MAX_LEVEL, MeshStack};
use torogao_phase3::doc::{MESH_FORMAT, MeshDoc, SkinWeight};
use torogao_phase3::stroke::{Falloff, Sample, Stroke, Symmetry, Tool};

fn cube_doc() -> MeshDoc {
    let positions = vec![
        [-0.5, -0.5, -0.5],
        [0.5, -0.5, -0.5],
        [0.5, 0.5, -0.5],
        [-0.5, 0.5, -0.5],
        [-0.5, -0.5, 0.5],
        [0.5, -0.5, 0.5],
        [0.5, 0.5, 0.5],
        [-0.5, 0.5, 0.5],
    ];
    let faces = vec![
        vec![0, 3, 2, 1],
        vec![4, 5, 6, 7],
        vec![0, 1, 5, 4],
        vec![3, 7, 6, 2],
        vec![0, 4, 7, 3],
        vec![1, 2, 6, 5],
    ];
    let n = positions.len();
    MeshDoc {
        format: MESH_FORMAT.to_string(),
        name: "cube".to_string(),
        level: 0,
        uv: vec![[0.25, 0.75]; n],
        uv_atlas: Vec::new(),
        mask: vec![0.0; n],
        weights: (0..n)
            .map(|_| {
                vec![SkinWeight {
                    bone: 0,
                    weight: 1.0,
                }]
            })
            .collect(),
        positions,
        faces,
        seams: Vec::new(),
        donors: Vec::new(),
    }
}

fn stroke(tool: Tool, level: u8, pos: [f32; 3]) -> Stroke {
    Stroke {
        tool,
        samples: vec![Sample {
            pos,
            radius: 0.9,
            strength: 0.5,
        }],
        radius_curve: Vec::new(),
        strength_curve: Vec::new(),
        falloff: Falloff::Smooth,
        seed: 42,
        symmetry: Symmetry::None,
        level,
        direction: 1,
        mask_target: 1.0,
    }
}

fn stack_with(doc: MeshDoc) -> MeshStack {
    let mut stack = MeshStack::new();
    stack.execute(&Command::MeshNew(doc)).unwrap();
    stack
}

// ---------- validation half ----------

#[test]
fn split_determinism_5of5() {
    for target in [2_000usize, 18_000] {
        let report = run_split_determinism(target).unwrap();
        assert_eq!(
            report.identical, 5,
            "split at target {target}: {}/5 identical",
            report.identical
        );
        assert!(report.level1_vertices > report.base_vertices);
    }
}

#[test]
fn split_counts_and_child_topology() {
    // Cube: 8 verts, 12 edges, 6 quad faces -> level 1
    // has 8 + 12 + 6 = 26 verts and 24 quad faces.
    let mut stack = stack_with(cube_doc());
    stack.execute(&Command::SetLevel(1)).unwrap();
    let l1 = stack.level_document(1).unwrap();
    assert_eq!(l1.vertex_count(), 26);
    assert_eq!(l1.faces.len(), 24);
    assert!(l1.faces.iter().all(|f| f.len() == 4), "quad split must stay quad");
    assert_eq!(l1.level, 1);
    // Original vertices keep index and exact position.
    let l0 = stack.level_document(0).unwrap();
    for i in 0..8 {
        assert_eq!(l1.positions[i], l0.positions[i]);
    }
    // Manifoldness at level 1: every edge in exactly 2 faces.
    let mut edges: Vec<(u32, u32)> = Vec::new();
    for face in &l1.faces {
        for k in 0..face.len() {
            let (a, b) = (face[k], face[(k + 1) % face.len()]);
            edges.push(if a < b { (a, b) } else { (b, a) });
        }
    }
    edges.sort();
    let mut i = 0;
    while i < edges.len() {
        let mut j = i;
        while j < edges.len() && edges[j] == edges[i] {
            j += 1;
        }
        assert_eq!(j - i, 2, "level-1 edge {:?} in {} faces", edges[i], j - i);
        i = j;
    }
}

#[test]
fn attribute_correspondence_zero_orphans_counted() {
    let mut stack = stack_with(sphere_doc(2_000, "attrs"));
    stack.execute(&Command::SetLevel(1)).unwrap();
    stack.execute(&Command::SetLevel(2)).unwrap();
    for level in [1u8, 2] {
        let doc = stack.level_document(level).unwrap();
        let n = doc.vertex_count();
        // Correspondence exists by count: every section
        // is exactly vertex-length.
        assert_eq!(doc.uv.len(), n, "level {level} uv length");
        assert_eq!(doc.mask.len(), n, "level {level} mask length");
        assert_eq!(doc.weights.len(), n, "level {level} weights length");
        // Orphans counted, not asserted: a vertex is an
        // orphan if its weight list is empty while the
        // base level carries weights for every vertex.
        let orphans = doc.weights.iter().filter(|w| w.is_empty()).count();
        assert_eq!(orphans, 0, "level {level} has {orphans} weight orphans");
        // Weight mass is preserved per vertex: the
        // fixture carries one unit weight per vertex,
        // and the averaging rule keeps the sum at 1.
        for (i, ws) in doc.weights.iter().enumerate() {
            let sum: f32 = ws.iter().map(|w| w.weight).sum();
            assert!(
                (sum - 1.0).abs() < 1e-6,
                "level {level} vertex {i} weight sum {sum} != 1"
            );
        }
        // UV and mask stay in range.
        assert!(doc.uv.iter().all(|u| u.iter().all(|c| (0.0..=1.0).contains(c))));
        assert!(doc.mask.iter().all(|m| (0.0..=1.0).contains(m)));
    }
}

#[test]
fn level_isolation_stroke_and_undo() {
    let mut stack = stack_with(sphere_doc(2_000, "iso"));
    let l0_before = stack.level_hash(0);
    stack.execute(&Command::SetLevel(1)).unwrap();
    assert_eq!(stack.level_hash(0), l0_before, "set_level rewrote level 0");
    let l1_before = stack.level_hash(1);
    // A stroke at level 1 leaves level 0 untouched.
    stack
        .execute(&Command::Sculpt(stroke(Tool::Draw, 1, [0.0, 1.0, 0.0])))
        .unwrap();
    assert_ne!(stack.level_hash(1), l1_before);
    assert_eq!(stack.level_hash(0), l0_before, "level-1 stroke rewrote level 0");
    // A stroke at level 0 (after switching back) leaves
    // level 1's stroke intact.
    stack.execute(&Command::SetLevel(0)).unwrap();
    let l1_stroked = stack.level_hash(1);
    stack
        .execute(&Command::Sculpt(stroke(Tool::Inflate, 0, [0.0, 1.0, 0.0])))
        .unwrap();
    assert_eq!(stack.level_hash(1), l1_stroked, "level-0 stroke rewrote level 1");
    // Undo order is global: the first undo removes the
    // level-0 stroke, the second undoes set_level(0),
    // the third removes the level-1 stroke — level 0
    // stays at its base hash throughout the level-1
    // undo, and level 1 returns to its unstroked hash.
    stack.execute(&Command::Undo).unwrap();
    stack.execute(&Command::Undo).unwrap();
    stack.execute(&Command::Undo).unwrap();
    assert_eq!(stack.level_hash(1), l1_before, "undo at level 1 left residue");
    assert_eq!(stack.level_hash(0), l0_before);
}

#[test]
fn digest_incremental_equals_cold_across_levels() {
    let mut stack = stack_with(sphere_doc(2_000, "digest2"));
    let check = |stack: &MeshStack, what: &str| {
        assert_eq!(stack.doc_hash(), stack.cold_doc_hash(), "after {what}");
        for level in 0..stack.level_count() {
            let doc = stack.level_document(level as u8).unwrap();
            assert_eq!(
                stack.level_hash(level as u8),
                doc.hash(),
                "level {level} digest diverged after {what}"
            );
        }
    };
    check(&stack, "mesh.new");
    stack
        .execute(&Command::Sculpt(stroke(Tool::Draw, 0, [0.0, 1.0, 0.0])))
        .unwrap();
    check(&stack, "level-0 stroke");
    stack.execute(&Command::SetLevel(1)).unwrap();
    check(&stack, "set_level 1");
    for tool in [
        Tool::Draw,
        Tool::Smooth,
        Tool::Grab,
        Tool::Pinch,
        Tool::Inflate,
        Tool::Scrape,
        Tool::Mask,
    ] {
        let mut s = stroke(tool, 1, [0.3, 0.8, 0.4]);
        if tool == Tool::Grab {
            s.samples.push(Sample {
                pos: [0.4, 0.8, 0.4],
                radius: 0.9,
                strength: 0.5,
            });
        }
        stack.execute(&Command::Sculpt(s)).unwrap();
        check(&stack, "level-1 stroke");
    }
    stack.execute(&Command::SetLevel(0)).unwrap();
    check(&stack, "set_level 0");
    stack.execute(&Command::Undo).unwrap();
    check(&stack, "undo");
    stack.execute(&Command::Redo).unwrap();
    check(&stack, "redo");
}

#[test]
fn set_level_undo_truncates_and_redo_rebuilds_byte_identically() {
    let mut stack = stack_with(cube_doc());
    stack.execute(&Command::SetLevel(2)).unwrap();
    assert_eq!(stack.level_count(), 3);
    let built = stack.artefact_bytes().unwrap();
    let hash = stack.doc_hash();
    stack.execute(&Command::Undo).unwrap();
    assert_eq!(stack.level_count(), 1);
    assert_eq!(stack.active_level(), 0);
    stack.execute(&Command::Redo).unwrap();
    assert_eq!(stack.level_count(), 3);
    assert_eq!(stack.artefact_bytes().unwrap(), built);
    assert_eq!(stack.doc_hash(), hash);
}

#[test]
fn cross_level_replay_5of5_at_working_sizes() {
    for target in [18_000usize, 34_000] {
        let report = run_multires_replay(target, 14).unwrap();
        assert_eq!(
            report.replay_identical, 5,
            "cross-level replay at {target}: {}/5, hash {}",
            report.replay_identical, report.hash
        );
        assert!(report.level1_vertices > report.base_vertices);
    }
}

#[test]
fn census_is_the_step2_census() {
    // Step 3 extended the census to 30 (repair,
    // retopo, UV); the Step 2 addition stands. The
    // full Step 3 census is pinned in tests/step3.rs.
    assert_eq!(CAPABILITIES.len(), 30);
    assert!(CAPABILITIES.contains(&"mesh.sculpt.set_level"));
}

// ---------- adversarial half ----------

#[test]
fn set_level_past_the_bound_is_refused_by_name() {
    let mut stack = stack_with(cube_doc());
    let before = stack.artefact_bytes().unwrap();
    let err = stack
        .execute(&Command::SetLevel(MAX_LEVEL + 1))
        .unwrap_err();
    assert_eq!(err.code, "LevelOutOfBounds");
    assert!(
        err.message.contains(&MAX_LEVEL.to_string()),
        "refusal names the bound: {err}"
    );
    assert_eq!(stack.artefact_bytes().unwrap(), before);
    assert_eq!(stack.level_count(), 1);
}

#[test]
fn stroke_at_unbuilt_level_is_refused_by_name() {
    let mut stack = stack_with(cube_doc());
    let before = stack.artefact_bytes().unwrap();
    let err = stack
        .execute(&Command::Sculpt(stroke(Tool::Draw, 2, [0.0, 0.0, 0.0])))
        .unwrap_err();
    assert_eq!(err.code, "LevelNotBuilt");
    assert_eq!(stack.artefact_bytes().unwrap(), before);
}

#[test]
fn stroke_at_built_but_inactive_level_is_refused_by_name() {
    let mut stack = stack_with(cube_doc());
    stack.execute(&Command::SetLevel(1)).unwrap();
    stack.execute(&Command::SetLevel(0)).unwrap();
    let before = stack.artefact_bytes().unwrap();
    let err = stack
        .execute(&Command::Sculpt(stroke(Tool::Draw, 1, [0.0, 0.0, 0.0])))
        .unwrap_err();
    assert_eq!(err.code, "LevelMismatch");
    assert_eq!(stack.artefact_bytes().unwrap(), before);
}

#[test]
fn determinism_attack_level_switch_storm() {
    // Build, stroke at both levels, switch repeatedly,
    // resume the op-log in a fresh stack, then undo and
    // redo the whole log: every hash reproduces.
    let mut stack = stack_with(sphere_doc(2_000, "storm"));
    let base_hash = stack.doc_hash();
    let script: Vec<Command> = vec![
        Command::Sculpt(stroke(Tool::Draw, 0, [0.0, 1.0, 0.0])),
        Command::SetLevel(1),
        Command::Sculpt(stroke(Tool::Draw, 1, [0.0, 1.0, 0.0])),
        Command::Sculpt(stroke(Tool::Mask, 1, [0.5, 0.5, 0.5])),
        Command::SetLevel(0),
        Command::Sculpt(stroke(Tool::Smooth, 0, [0.0, 1.0, 0.0])),
        Command::SetLevel(1),
        Command::Sculpt(stroke(Tool::Pinch, 1, [0.0, 0.0, 1.0])),
    ];
    for cmd in &script {
        stack.execute(cmd).unwrap();
    }
    let sculpted = stack.doc_hash();
    let sculpted_bytes = stack.artefact_bytes().unwrap();
    let resumed = MeshStack::resume(&stack.op_log_text()).unwrap();
    assert_eq!(resumed.doc_hash(), sculpted);
    assert_eq!(resumed.artefact_bytes().unwrap(), sculpted_bytes);
    let mut stack = resumed;
    for _ in 0..script.len() {
        stack.execute(&Command::Undo).unwrap();
    }
    assert_eq!(stack.doc_hash(), base_hash, "cross-level undo storm diverged");
    for _ in 0..script.len() {
        stack.execute(&Command::Redo).unwrap();
    }
    assert_eq!(stack.doc_hash(), sculpted, "cross-level redo storm diverged");
    assert_eq!(stack.artefact_bytes().unwrap(), sculpted_bytes);
}

#[test]
fn mesh_new_at_nonzero_level_is_refused_by_name() {
    let mut doc = cube_doc();
    doc.level = 2;
    let mut stack = MeshStack::new();
    let err = stack.execute(&Command::MeshNew(doc)).unwrap_err();
    assert_eq!(err.code, "LevelMismatch");
    assert_eq!(stack.level_count(), 0);
}
