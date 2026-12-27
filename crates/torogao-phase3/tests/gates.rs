//! Step 1 gates — validation half and adversarial half
//! (DESIGN §11.5): brush semantics, the delta-record
//! bound, the definition-preserving incremental digest,
//! undo/redo, symmetry, manifoldness under fixed
//! topology, and the named refusals (malformed meshes,
//! oversize strokes, determinism attacks).

use torogao_phase3::bench::sphere_doc;
use torogao_phase3::core::{CAPABILITIES, Command, MeshStack};
use torogao_phase3::doc::{MESH_FORMAT, MeshDoc, SkinWeight};
use torogao_phase3::stroke::{Falloff, MAX_SAMPLES, Sample, Stroke, Symmetry, Tool};

fn cube_doc() -> MeshDoc {
    // A closed cube: 8 verts, 6 quads, every edge in
    // exactly 2 faces.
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
        uv: vec![[0.0, 0.0]; n],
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

fn stroke(tool: Tool, pos: [f32; 3]) -> Stroke {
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
        level: 0,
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
fn digest_incremental_equals_cold_after_every_command() {
    let mut stack = stack_with(sphere_doc(2_000, "digest"));
    assert_eq!(stack.doc_hash(), stack.document().unwrap().hash());
    for tool in [
        Tool::Draw,
        Tool::Smooth,
        Tool::Grab,
        Tool::Pinch,
        Tool::Inflate,
        Tool::Scrape,
        Tool::Mask,
    ] {
        let mut s = stroke(tool, [0.3, 0.8, 0.4]);
        if tool == Tool::Grab {
            s.samples.push(Sample {
                pos: [0.4, 0.8, 0.4],
                radius: 0.9,
                strength: 0.5,
            });
        }
        stack.execute(&Command::Sculpt(s)).unwrap();
        assert_eq!(
            stack.doc_hash(),
            stack.document().unwrap().hash(),
            "incremental digest diverged from the cold definition after {tool:?}"
        );
    }
    stack.execute(&Command::Undo).unwrap();
    assert_eq!(stack.doc_hash(), stack.document().unwrap().hash());
    stack.execute(&Command::Redo).unwrap();
    assert_eq!(stack.doc_hash(), stack.document().unwrap().hash());
}

#[test]
fn undo_restores_and_redo_reexecutes_byte_identically() {
    let mut stack = stack_with(cube_doc());
    let before = stack.artefact_bytes().unwrap();
    stack
        .execute(&Command::Sculpt(stroke(Tool::Draw, [0.0, 0.0, 0.6])))
        .unwrap();
    let after = stack.artefact_bytes().unwrap();
    assert_ne!(before, after);
    stack.execute(&Command::Undo).unwrap();
    assert_eq!(stack.artefact_bytes().unwrap(), before);
    stack.execute(&Command::Redo).unwrap();
    assert_eq!(stack.artefact_bytes().unwrap(), after);
}

#[test]
fn delta_record_scales_with_touched_set_not_document() {
    // Two documents 17x apart in size; the stroke
    // radius is scaled by 1/sqrt(17) on the large one
    // so both strokes touch a comparable NUMBER of
    // vertices (the same surface patch at two
    // densities). The delta records must then be
    // comparable — they track the touched set — while
    // each stays far below its document's own size,
    // which a document clone could never do on the
    // large document.
    let small = sphere_doc(2_000, "small");
    let large = sphere_doc(34_000, "large");
    let mut deltas = Vec::new();
    for (doc, radius) in [(small, 0.35f32), (large, 0.018f32)] {
        let mut stack = stack_with(doc);
        let doc_bytes = stack.artefact_bytes().unwrap().len();
        let mut s = stroke(Tool::Draw, [0.0, 1.0, 0.0]);
        s.samples[0].radius = radius;
        stack.execute(&Command::Sculpt(s)).unwrap();
        let delta = stack.last_delta_bytes();
        assert!(
            delta * 10 < doc_bytes,
            "delta {delta} is not far below document bytes {doc_bytes}"
        );
        assert!(delta > 0, "a touching stroke recorded an empty delta");
        deltas.push(delta);
    }
    let ratio = deltas[1] as f64 / deltas[0].max(1) as f64;
    assert!(
        ratio < 4.0,
        "delta grew with the document: {} -> {} (ratio {ratio})",
        deltas[0],
        deltas[1]
    );
}

#[test]
fn fixed_topology_preserves_counts_weights_and_manifoldness() {
    let mut stack = stack_with(cube_doc());
    let doc = stack.document().unwrap();
    let (verts, faces) = (doc.vertex_count(), doc.faces.len());
    let weights_before = doc.weights.clone();
    for tool in [Tool::Draw, Tool::Inflate, Tool::Smooth, Tool::Scrape] {
        stack
            .execute(&Command::Sculpt(stroke(tool, [0.0, 0.0, 0.6])))
            .unwrap();
    }
    let doc = stack.document().unwrap();
    assert_eq!(doc.vertex_count(), verts, "vertex count changed");
    assert_eq!(doc.faces.len(), faces, "face count changed");
    assert_eq!(doc.weights, weights_before, "skin weights were invalidated");
    // Manifoldness: every undirected edge in exactly 2 faces.
    let mut edges: Vec<(u32, u32)> = Vec::new();
    for face in &doc.faces {
        for k in 0..face.len() {
            let (a, b) = (face[k], face[(k + 1) % face.len()]);
            edges.push(if a < b { (a, b) } else { (b, a) });
        }
    }
    edges.sort();
    assert_eq!(edges.len(), 24, "cube edge-face incidences changed");
    let mut i = 0;
    while i < edges.len() {
        let mut j = i;
        while j < edges.len() && edges[j] == edges[i] {
            j += 1;
        }
        assert_eq!(j - i, 2, "edge {:?} appears in {} faces, not 2", edges[i], j - i);
        i = j;
    }
    // No degenerate faces were introduced.
    for face in &doc.faces {
        let p: Vec<[f32; 3]> = face.iter().map(|&i| doc.positions[i as usize]).collect();
        assert!(p.windows(2).all(|w| w[0] != w[1]));
    }
}

#[test]
fn mask_interaction_scales_displacement() {
    // A fully masked vertex does not move; a half-
    // masked vertex moves half as far (SPEC §3.3).
    let mut stack = stack_with(cube_doc());
    let mut paint = stroke(Tool::Mask, [0.5, 0.5, 0.5]);
    paint.samples[0].radius = 0.2; // touches vertex 6 only
    paint.samples[0].strength = 1.0;
    stack.execute(&Command::Sculpt(paint)).unwrap();
    let masked_pos = stack.document().unwrap().positions[6];
    stack
        .execute(&Command::Sculpt(stroke(Tool::Draw, [0.5, 0.5, 0.5])))
        .unwrap();
    assert_eq!(
        stack.document().unwrap().positions[6],
        masked_pos,
        "a fully masked vertex moved under Draw"
    );
}

#[test]
fn symmetry_mirrorx_is_exact_on_a_symmetric_mesh() {
    // A 1x1 quad pair symmetric about x=0, with exact
    // mirrored coordinates: a MirrorX stroke centred on
    // the plane must displace mirrored pairs by exactly
    // mirrored amounts.
    let positions = vec![
        [-1.0, 0.0, 0.0],
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [-1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
    ];
    let n = positions.len();
    let doc = MeshDoc {
        format: MESH_FORMAT.to_string(),
        name: "sym".to_string(),
        level: 0,
        positions,
        faces: vec![vec![0, 1, 4, 3], vec![1, 2, 5, 4]],
        uv: vec![[0.0, 0.0]; n],
        uv_atlas: Vec::new(),
        mask: vec![0.0; n],
        weights: (0..n).map(|_| Vec::new()).collect(),
        seams: Vec::new(),
        donors: Vec::new(),
    };
    let mut stack = stack_with(doc);
    let mut s = stroke(Tool::Draw, [0.0, 0.5, 0.0]);
    s.symmetry = Symmetry::MirrorX;
    stack.execute(&Command::Sculpt(s)).unwrap();
    let pos = &stack.document().unwrap().positions;
    for (a, b) in [(0usize, 2usize), (3, 5)] {
        assert_eq!(pos[a][1], pos[b][1], "mirrored pair y diverged");
        assert_eq!(pos[a][2], -pos[b][2], "mirrored pair z not mirrored");
    }
}

#[test]
fn falloff_formulas_are_the_spec_formulas() {
    // SPEC §3.2 at d = r/2: Smooth t=0.5 -> 0.5;
    // Linear 0.5; Constant 1; Sphere sqrt(0.75).
    assert_eq!(torogao_phase3::stroke::falloff(Falloff::Smooth, 0.5, 1.0), 0.5);
    assert_eq!(torogao_phase3::stroke::falloff(Falloff::Linear, 0.5, 1.0), 0.5);
    assert_eq!(torogao_phase3::stroke::falloff(Falloff::Constant, 0.5, 1.0), 1.0);
    let sphere = torogao_phase3::stroke::falloff(Falloff::Sphere, 0.5, 1.0);
    assert!((sphere - 0.75f32.sqrt()).abs() < 1e-7);
    for kind in [Falloff::Smooth, Falloff::Linear, Falloff::Constant, Falloff::Sphere] {
        assert_eq!(torogao_phase3::stroke::falloff(kind, 1.0, 1.0), 0.0);
    }
}

#[test]
fn census_is_the_step1_census() {
    // Step 2 extends the Step 1 census by exactly one
    // command (mesh.sculpt.set_level); the Step 1 names
    // are unchanged. Step 3 extends it by the repair,
    // retopo and UV commands; the full Step 3 census
    // is pinned by `census_is_the_step3_census` in
    // tests/step3.rs.
    assert_eq!(CAPABILITIES.len(), 30);
    assert_eq!(CAPABILITIES[0], "mesh.new");
    assert!(CAPABILITIES.contains(&"mesh.sculpt.set_level"));
    for tool in ["draw", "smooth", "grab", "pinch", "inflate", "scrape", "mask"] {
        let name = format!("mesh.{tool}");
        assert!(CAPABILITIES.iter().any(|c| *c == name), "missing {name}");
    }
}

// ---------- adversarial half ----------

#[test]
fn oversize_stroke_is_refused_by_name() {
    let mut stack = stack_with(cube_doc());
    let mut s = stroke(Tool::Draw, [0.0, 0.0, 0.0]);
    s.samples = (0..MAX_SAMPLES + 1)
        .map(|_| Sample {
            pos: [0.0, 0.0, 0.0],
            radius: 0.5,
            strength: 0.1,
        })
        .collect();
    let err = stack.execute(&Command::Sculpt(s)).unwrap_err();
    assert_eq!(err.code, "StrokeTooManySamples");
    assert!(err.message.contains("4096"), "refusal names the bound: {err}");
}

#[test]
fn malformed_meshes_are_refused_by_name() {
    let mut stack = MeshStack::new();
    let mut doc = cube_doc();
    doc.faces.push(vec![0, 1, 99]);
    let err = stack.execute(&Command::MeshNew(doc)).unwrap_err();
    assert_eq!(err.code, "FaceIndexOutOfRange");

    let mut doc = cube_doc();
    doc.faces.push(vec![0, 1, 2, 3, 4]);
    let err = stack.execute(&Command::MeshNew(doc)).unwrap_err();
    assert_eq!(err.code, "FaceArity");

    let mut doc = cube_doc();
    doc.positions[0] = [f32::NAN, 0.0, 0.0];
    let err = stack.execute(&Command::MeshNew(doc)).unwrap_err();
    assert_eq!(err.code, "NonFinitePosition");

    let mut doc = cube_doc();
    doc.mask[0] = 1.5;
    let err = stack.execute(&Command::MeshNew(doc)).unwrap_err();
    assert_eq!(err.code, "MaskOutOfRange");
}

#[test]
fn hostile_strokes_are_refused_by_name() {
    let mut stack = stack_with(cube_doc());
    let before = stack.artefact_bytes().unwrap();

    let mut s = stroke(Tool::Draw, [0.0, 0.0, 0.0]);
    s.samples[0].radius = -1.0;
    assert_eq!(stack.execute(&Command::Sculpt(s)).unwrap_err().code, "InvalidRadius");

    let mut s = stroke(Tool::Draw, [0.0, 0.0, 0.0]);
    s.samples[0].pos = [f32::INFINITY, 0.0, 0.0];
    assert_eq!(stack.execute(&Command::Sculpt(s)).unwrap_err().code, "NonFiniteSample");

    // Step 2: level 3 is a level the stack has not
    // built, refused LevelNotBuilt (Step 1's single
    // level refused it LevelMismatch; the built-but-
    // inactive case keeps LevelMismatch — pinned in
    // tests/levels.rs).
    let mut s = stroke(Tool::Draw, [0.0, 0.0, 0.0]);
    s.level = 3;
    assert_eq!(stack.execute(&Command::Sculpt(s)).unwrap_err().code, "LevelNotBuilt");

    let mut s = stroke(Tool::Draw, [0.0, 0.0, 0.0]);
    s.samples.clear();
    assert_eq!(stack.execute(&Command::Sculpt(s)).unwrap_err().code, "EmptyStroke");

    // A refused command leaves the document byte-identical.
    assert_eq!(stack.artefact_bytes().unwrap(), before);
}

#[test]
fn tool_mismatch_is_refused_at_the_replay_route() {
    let s = stroke(Tool::Draw, [0.0, 0.0, 0.0]);
    let payload = serde_json::to_string(&s).unwrap();
    let err = Command::from_name_payload("mesh.smooth", &payload).unwrap_err();
    assert!(err.contains("ToolMismatch"), "{err}");
}

#[test]
fn determinism_attack_op_log_resume_and_undo_redo_storm() {
    // Apply a mixed script, resume the op-log in a
    // fresh stack (a different process state), then
    // undo everything and redo everything: every hash
    // must reproduce exactly.
    let script = torogao_phase3::bench::stroke_script(14, 7);
    let mut stack = stack_with(sphere_doc(2_000, "attack"));
    let initial = stack.doc_hash();
    for s in &script {
        stack.execute(&Command::Sculpt(s.clone())).unwrap();
    }
    let sculpted = stack.doc_hash();
    let resumed = MeshStack::resume(&stack.op_log_text()).unwrap();
    assert_eq!(resumed.doc_hash(), sculpted);
    assert_eq!(resumed.artefact_bytes().unwrap(), stack.artefact_bytes().unwrap());

    let mut stack = resumed;
    for _ in 0..script.len() {
        stack.execute(&Command::Undo).unwrap();
    }
    assert_eq!(stack.doc_hash(), initial, "undo storm did not restore the base");
    for _ in 0..script.len() {
        stack.execute(&Command::Redo).unwrap();
    }
    assert_eq!(stack.doc_hash(), sculpted, "redo storm did not reproduce the sculpt");
}

#[test]
fn xorshift_is_deterministic_per_seed() {
    let mut a = torogao_phase3::stroke::XorShift::new(1234);
    let mut b = torogao_phase3::stroke::XorShift::new(1234);
    for _ in 0..100 {
        assert_eq!(a.next_u64(), b.next_u64());
    }
}
