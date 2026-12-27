//! Step 3 legs (SPEC §5/§6): the exact census, the
//! bounded repair set, the retopo session, and the UV
//! chain — validation half and adversarial half, in
//! the house pattern. Gate-scale numbers live in the
//! measure report (`measure-step3.json`); these legs
//! pin behaviour at small sizes.

use torogao_phase3::bench::sphere_doc;
use torogao_phase3::core::{CAPABILITIES, Command, MeshStack};
use torogao_phase3::doc::{MESH_FORMAT, MeshDoc, SkinWeight};
use torogao_phase3::repair;
use torogao_phase3::retopo;
use torogao_phase3::uv;

fn doc(name: &str, positions: Vec<[f32; 3]>, faces: Vec<Vec<u32>>) -> MeshDoc {
    let n = positions.len();
    MeshDoc {
        format: MESH_FORMAT.to_string(),
        name: name.to_string(),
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

fn cube_doc() -> MeshDoc {
    doc(
        "cube",
        vec![
            [-0.5, -0.5, -0.5],
            [0.5, -0.5, -0.5],
            [0.5, 0.5, -0.5],
            [-0.5, 0.5, -0.5],
            [-0.5, -0.5, 0.5],
            [0.5, -0.5, 0.5],
            [0.5, 0.5, 0.5],
            [-0.5, 0.5, 0.5],
        ],
        vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![3, 7, 6, 2],
            vec![0, 4, 7, 3],
            vec![1, 2, 6, 5],
        ],
    )
}

/// A flat 3x3-vertex grid in the z=0 plane (4 quads),
/// optionally missing the centre quad.
fn grid_doc(missing_centre: bool) -> MeshDoc {
    let mut positions = Vec::new();
    for j in 0..3 {
        for i in 0..3 {
            positions.push([i as f32, j as f32, 0.0]);
        }
    }
    let at = |j: u32, i: u32| j * 3 + i;
    let mut faces = Vec::new();
    for j in 0..2 {
        for i in 0..2 {
            if missing_centre && i == 0 && j == 0 {
                continue;
            }
            faces.push(vec![at(j, i), at(j, i + 1), at(j + 1, i + 1), at(j + 1, i)]);
        }
    }
    doc("grid", positions, faces)
}

fn stack_with(d: MeshDoc) -> MeshStack {
    let mut stack = MeshStack::new();
    stack.execute(&Command::MeshNew(d)).unwrap();
    stack
}

// ---------- census ----------

#[test]
fn census_is_the_step3_census() {
    let expected: [&str; 30] = [
        "mesh.new",
        "mesh.draw",
        "mesh.smooth",
        "mesh.grab",
        "mesh.pinch",
        "mesh.inflate",
        "mesh.scrape",
        "mesh.mask",
        "mesh.sculpt.set_level",
        "mesh.repair.merge_duplicates",
        "mesh.repair.weld",
        "mesh.repair.fill_holes",
        "mesh.repair.remove_degenerate",
        "mesh.repair.fix_normals",
        "mesh.repair.make_manifold",
        "mesh.retopo.begin",
        "mesh.retopo.project",
        "mesh.retopo.quad_patch",
        "mesh.retopo.quad_extend",
        "mesh.retopo.relax",
        "mesh.retopo.commit",
        "mesh.uv.seam_mark",
        "mesh.uv.seam_clear",
        "mesh.uv.unwrap",
        "mesh.uv.pack",
        "mesh.uv.repair",
        "mesh.undo",
        "mesh.redo",
        "mesh.export",
        "mesh.viewport.describe",
    ];
    assert_eq!(CAPABILITIES, expected);
}

#[test]
fn step3_payloads_round_trip() {
    // Every Step 3 command survives name + payload
    // text -> command, byte-identical.
    let cases: Vec<Command> = vec![
        Command::RepairMergeDuplicates(repair::MergeDuplicates { epsilon: 0.25 }),
        Command::RepairWeld(repair::Weld { epsilon: 0.0 }),
        Command::RepairFillHoles(repair::FillHoles { max_loop: 12 }),
        Command::RepairRemoveDegenerate(repair::RemoveDegenerate { epsilon: 0.5 }),
        Command::RepairFixNormals,
        Command::RepairMakeManifold,
        Command::RetopoBegin(retopo::Begin {
            source_level: Some(2),
            name: Some("head-retopo".to_string()),
        }),
        Command::RetopoProject,
        Command::RetopoQuadPatch(retopo::QuadPatch {
            cols: 8,
            rows: 5,
            open: true,
        }),
        Command::RetopoQuadExtend(retopo::QuadExtend { rows: 3 }),
        Command::RetopoRelax(retopo::Relax {
            iterations: 2,
            strength: 0.5,
        }),
        Command::RetopoCommit(retopo::Commit {
            max_verts: Some(100),
            min_quad_ratio: Some(0.5),
        }),
        Command::UvSeamMark(uv::SeamMark {
            edges: vec![[1, 2], [3, 4]],
        }),
        Command::UvSeamClear(uv::SeamClear {
            edges: vec![[1, 2]],
            all: false,
        }),
        Command::UvUnwrap(uv::Unwrap { iterations: 7 }),
        Command::UvPack(uv::Pack {
            margin: 0.02,
            resolution: 1024,
        }),
        Command::UvRepair(uv::UvRepair {
            fixes: vec!["flipped".to_string()],
            overlap_groups: vec![vec![1, 2]],
        }),
    ];
    assert_eq!(cases.len(), 17);
    for cmd in &cases {
        let back = Command::from_name_payload(cmd.name(), &cmd.payload_text())
            .unwrap_or_else(|e| panic!("{} did not parse back: {e}", cmd.name()));
        assert_eq!(&back, cmd, "{} did not round-trip", cmd.name());
    }
    // Empty payloads parse to the defaults.
    for (name, cmd) in [
        (
            "mesh.repair.merge_duplicates",
            Command::RepairMergeDuplicates(repair::MergeDuplicates { epsilon: 0.0 }),
        ),
        (
            "mesh.retopo.quad_patch",
            Command::RetopoQuadPatch(retopo::QuadPatch {
                cols: 80,
                rows: 45,
                open: false,
            }),
        ),
        (
            "mesh.uv.unwrap",
            Command::UvUnwrap(uv::Unwrap::default()),
        ),
    ] {
        assert_eq!(
            Command::from_name_payload(name, "").unwrap(),
            cmd,
            "{name} empty payload is not the default"
        );
        assert_eq!(
            Command::from_name_payload(name, "{}").unwrap(),
            cmd,
            "{name} {{}} payload is not the default"
        );
    }
}

// ---------- repair ----------

#[test]
fn merge_duplicates_merges_the_lowest_index_wins() {
    // Two quads side by side; the right quad addresses
    // its shared-edge vertices through duplicates
    // (indices 4 and 5 repeat 1 and 2's positions).
    let mut d = grid_doc(false);
    d.positions.push([1.0, 0.0, 0.0]); // 9 == vertex 1
    d.positions.push([1.0, 1.0, 0.0]); // 10 == vertex 4
    d.uv.push([0.0, 0.0]);
    d.uv.push([0.0, 0.0]);
    d.mask.push(0.0);
    d.mask.push(0.0);
    d.weights.push(vec![SkinWeight {
        bone: 0,
        weight: 1.0,
    }]);
    d.weights.push(vec![SkinWeight {
        bone: 0,
        weight: 1.0,
    }]);
    // Right-top quad now uses the duplicates.
    let f = &mut d.faces[3];
    assert_eq!(f, &vec![4, 5, 8, 7]);
    f[0] = 10;
    f[3] = 9;
    let (out, stats) = repair::merge_duplicates(&d, &repair::MergeDuplicates { epsilon: 0.0 })
        .unwrap();
    assert_eq!(stats.merged_vertices, 2);
    assert_eq!(out.vertex_count(), 9);
    assert_eq!(out.faces.len(), 4, "no face should drop");
    out.validate().unwrap();
}

#[test]
fn weld_drops_exact_duplicate_faces_merge_keeps_them() {
    let mut d = grid_doc(false);
    let dup = d.faces[0].clone();
    d.faces.push(dup);
    let (merged, mstats) =
        repair::merge_duplicates(&d, &repair::MergeDuplicates { epsilon: 0.0 }).unwrap();
    assert_eq!(merged.faces.len(), 5);
    assert_eq!(mstats.duplicate_faces, 0);
    let (welded, wstats) = repair::weld(&d, &repair::Weld { epsilon: 0.0 }).unwrap();
    assert_eq!(welded.faces.len(), 4);
    assert_eq!(wstats.duplicate_faces, 1);
}

#[test]
fn merge_refuses_a_bad_epsilon() {
    let d = grid_doc(false);
    let err = repair::merge_duplicates(&d, &repair::MergeDuplicates { epsilon: -1.0 })
        .unwrap_err();
    assert_eq!(err.code, "InvalidEpsilon");
}

/// A 4x4-vertex grid (3x3 quads) with the CENTRE
/// quad removed: two distinct boundary loops (the
/// hole's 4-loop and the sheet's 12-loop).
fn centre_holed_grid() -> MeshDoc {
    let mut positions = Vec::new();
    for j in 0..4 {
        for i in 0..4 {
            positions.push([i as f32, j as f32, 0.0]);
        }
    }
    let at = |j: u32, i: u32| j * 4 + i;
    let mut faces = Vec::new();
    for j in 0..3 {
        for i in 0..3 {
            if i == 1 && j == 1 {
                continue;
            }
            faces.push(vec![at(j, i), at(j, i + 1), at(j + 1, i + 1), at(j + 1, i)]);
        }
    }
    doc("holed", positions, faces)
}

#[test]
fn fill_holes_closes_a_missing_quad() {
    let d = centre_holed_grid();
    assert_eq!(d.faces.len(), 8);
    // fill_holes fans EVERY boundary loop: the hole
    // (4 verts -> centroid + 4 triangles) and the
    // outer boundary (12 verts -> centroid + 12
    // triangles). The result is a closed manifold.
    let (out, _filled) =
        repair::fill_holes(&d, &repair::FillHoles { max_loop: 4096 }).unwrap();
    assert_eq!(out.faces.len(), 8 + 4 + 12);
    let ef = torogao_phase3::doc::edge_faces(&out);
    for ((_, _), faces) in &ef {
        assert_eq!(faces.len(), 2, "edge not in exactly 2 faces after fill");
    }
    out.validate().unwrap();
}

#[test]
fn fill_holes_refuses_an_oversize_loop() {
    let d = centre_holed_grid();
    let err = repair::fill_holes(&d, &repair::FillHoles { max_loop: 3 }).unwrap_err();
    assert_eq!(err.code, "FillLoopTooLarge");
}

#[test]
fn remove_degenerate_drops_zero_area_faces_only() {
    let mut d = grid_doc(false);
    // A degenerate face: three collinear vertices.
    d.faces.push(vec![0, 1, 2]);
    let (out, removed) =
        repair::remove_degenerate(&d, &repair::RemoveDegenerate { epsilon: 0.0 }).unwrap();
    assert_eq!(removed, 1);
    assert_eq!(out.faces.len(), 4);
    assert_eq!(out.vertex_count(), d.vertex_count(), "vertex buffer is untouched");
}

#[test]
fn fix_normals_refuses_non_manifold_and_passes_a_cube() {
    // Three triangles sharing one edge: not manifold.
    let bad = doc(
        "bad",
        vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0],
            [0.0, 0.0, 1.0],
        ],
        vec![vec![0, 1, 2], vec![1, 0, 3], vec![0, 1, 4]],
    );
    let mut stack = stack_with(bad);
    let err = stack.execute(&Command::RepairFixNormals).unwrap_err();
    assert_eq!(err.code, "NonManifoldInput");
    // A cube passes and its bytes do not change
    // (normals are derived state, not document data).
    let cube = cube_doc();
    let before = cube.hash();
    let mut stack = stack_with(cube);
    stack.execute(&Command::RepairFixNormals).unwrap();
    assert_eq!(stack.document().unwrap().hash(), before);
}

#[test]
fn make_manifold_splits_an_overfull_edge() {
    let bad = doc(
        "bad",
        vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0],
            [0.0, 0.0, 1.0],
        ],
        vec![vec![0, 1, 2], vec![1, 0, 3], vec![0, 1, 4]],
    );
    assert_eq!(repair::overfull_edges(&bad).len(), 1);
    let out = repair::make_manifold(&bad).unwrap();
    assert!(
        repair::overfull_edges(&out).is_empty(),
        "overfull edges remain after make_manifold"
    );
    assert!(repair::all_fans_connected(&out));
    out.validate().unwrap();
}

#[test]
fn make_manifold_splits_a_shared_vertex_fan() {
    // Two tetrahedra touching at vertex 0 only: the
    // fan at 0 is two disconnected shells.
    let tet = |base: u32, off: [f32; 3]| -> Vec<Vec<u32>> {
        vec![
            vec![0, base, base + 1],
            vec![0, base + 1, base + 2],
            vec![0, base + 2, base],
            vec![base, base + 2, base + 1],
        ]
        .into_iter()
        .map(|f| {
            let _ = off;
            f
        })
        .collect()
    };
    let mut positions = vec![[0.0, 0.0, 0.0]];
    positions.extend([
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [-1.0, 0.0, 0.0],
        [0.0, -1.0, 0.0],
        [0.0, 0.0, -1.0],
    ]);
    let mut faces = tet(1, [0.0; 3]);
    faces.extend(tet(4, [0.0; 3]));
    let d = doc("two-tet", positions, faces);
    assert!(!repair::all_fans_connected(&d));
    let out = repair::make_manifold(&d).unwrap();
    assert!(repair::all_fans_connected(&out));
    assert_eq!(out.vertex_count(), 8, "the shared vertex splits in two");
    out.validate().unwrap();
}

// ---------- retopo ----------

fn session_stack() -> MeshStack {
    let mut stack = stack_with(sphere_doc(300, "session"));
    stack
        .execute(&Command::RetopoBegin(retopo::Begin {
            source_level: None,
            name: None,
        }))
        .unwrap();
    stack
}

#[test]
fn quad_patch_counts_at_gate_and_small_sizes() {
    let source = sphere_doc(300, "patch-source");
    let patch = retopo::quad_patch(
        &source,
        "t",
        &retopo::QuadPatch {
            cols: 80,
            rows: 45,
            open: false,
        },
    )
    .unwrap();
    assert_eq!(patch.vertex_count(), 3522);
    let quads = patch.faces.iter().filter(|f| f.len() == 4).count();
    let tris = patch.faces.iter().filter(|f| f.len() == 3).count();
    assert_eq!(quads, 3440);
    assert_eq!(tris, 160);
    let ratio = quads as f32 / patch.faces.len() as f32;
    assert!((ratio - 0.9556).abs() < 0.001, "quad ratio {ratio}");
    // Signed volume is positive (outward winding).
    let mut vol = 0.0f32;
    for face in &patch.faces {
        let p = |i: usize| patch.positions[face[i] as usize];
        for k in 1..face.len() - 1 {
            let (a, b, c) = (p(0), p(k), p(k + 1));
            vol += (a[0] * (b[1] * c[2] - b[2] * c[1])
                - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0]))
                / 6.0;
        }
    }
    assert!(vol > 0.0, "patch signed volume {vol}");
    patch.validate().unwrap();
}

#[test]
fn retopo_session_flow_and_commit() {
    let mut stack = session_stack();
    assert!(stack.in_retopo_session());
    stack
        .execute(&Command::RetopoQuadPatch(retopo::QuadPatch {
            cols: 8,
            rows: 5,
            open: false,
        }))
        .unwrap();
    assert_eq!(stack.retopo_target().unwrap().vertex_count(), 34);
    stack.execute(&Command::RetopoProject).unwrap();
    stack
        .execute(&Command::RetopoRelax(retopo::Relax {
            iterations: 1,
            strength: 1.0,
        }))
        .unwrap();
    // Default budgets refuse the small patch (quad
    // ratio 0.60 < 0.95) and name the failing check;
    // the session survives the refusal.
    let err = stack
        .execute(&Command::RetopoCommit(retopo::Commit {
            max_verts: None,
            min_quad_ratio: None,
        }))
        .unwrap_err();
    assert_eq!(err.code, "CommitChecksFailed");
    assert!(err.message.contains("QuadRatioBelow"), "{err}");
    assert!(stack.in_retopo_session());
    // Explicit budgets commit; the stack's document
    // becomes the target and the session clears.
    stack
        .execute(&Command::RetopoCommit(retopo::Commit {
            max_verts: Some(8000),
            min_quad_ratio: Some(0.5),
        }))
        .unwrap();
    assert!(!stack.in_retopo_session());
    assert_eq!(stack.document().unwrap().vertex_count(), 34);
}

#[test]
fn retopo_commands_refuse_outside_a_session() {
    let mut stack = stack_with(sphere_doc(300, "nosession"));
    let err = stack.execute(&Command::RetopoProject).unwrap_err();
    assert_eq!(err.code, "NoRetopoSession");
}

#[test]
fn retopo_project_is_deterministic() {
    let run = || {
        let mut stack = session_stack();
        stack
            .execute(&Command::RetopoQuadPatch(retopo::QuadPatch {
                cols: 8,
                rows: 5,
                open: false,
            }))
            .unwrap();
        stack.execute(&Command::RetopoProject).unwrap();
        stack.retopo_target().unwrap().hash()
    };
    assert_eq!(run(), run());
}

#[test]
fn quad_extend_grows_an_open_patch_and_refuses_a_closed_one() {
    let source = sphere_doc(300, "extend-source");
    let open = retopo::quad_patch(
        &source,
        "t",
        &retopo::QuadPatch {
            cols: 6,
            rows: 4,
            open: true,
        },
    )
    .unwrap();
    assert_eq!(open.vertex_count(), 24);
    // quad_extend grows the patch's boundary loop
    // outward by a frame row per recorded row: the
    // 6x4 sheet's perimeter loop has 16 vertices, so
    // each row adds 16 vertices and 16 quads.
    let grown = retopo::quad_extend(
        &source,
        &open,
        &retopo::QuadExtend { rows: 2 },
    )
    .unwrap();
    assert_eq!(grown.vertex_count(), 24 + 2 * 16);
    assert_eq!(grown.faces.len(), 15 + 2 * 16);
    grown.validate().unwrap();
    let closed = retopo::quad_patch(
        &source,
        "t",
        &retopo::QuadPatch {
            cols: 8,
            rows: 5,
            open: false,
        },
    )
    .unwrap();
    let err = retopo::quad_extend(&source, &closed, &retopo::QuadExtend { rows: 1 })
        .unwrap_err();
    assert_eq!(err.code, "NoBoundaryLoop");
}

#[test]
fn session_undo_restores_the_target_and_begin() {
    let mut stack = session_stack();
    stack
        .execute(&Command::RetopoQuadPatch(retopo::QuadPatch {
            cols: 8,
            rows: 5,
            open: false,
        }))
        .unwrap();
    let patched = stack.retopo_target().unwrap().hash();
    stack.execute(&Command::Undo).unwrap();
    assert_eq!(stack.retopo_target().unwrap().vertex_count(), 0);
    stack.execute(&Command::Redo).unwrap();
    assert_eq!(stack.retopo_target().unwrap().hash(), patched);
    stack.execute(&Command::Undo).unwrap();
    stack.execute(&Command::Undo).unwrap();
    assert!(!stack.in_retopo_session(), "undoing begin clears the session");
}

// ---------- UV ----------

#[test]
fn seam_mark_refusals_are_named() {
    let d = cube_doc();
    let mark = |edges: Vec<[u32; 2]>| uv::seam_mark(&d, &uv::SeamMark { edges });
    assert_eq!(mark(vec![]).unwrap_err().code, "EmptySeamList");
    assert_eq!(mark(vec![[1, 1]]).unwrap_err().code, "SeamSelfEdge");
    assert_eq!(mark(vec![[1, 99]]).unwrap_err().code, "SeamIndexOutOfRange");
    // (0, 2) is a diagonal of the cube's back face,
    // not an edge.
    assert_eq!(mark(vec![[0, 2]]).unwrap_err().code, "SeamNotAnEdge");
    assert_eq!(
        mark(vec![[0, 1], [1, 0]]).unwrap_err().code,
        "SeamDuplicate"
    );
    let seams = mark(vec![[1, 0]]).unwrap();
    assert_eq!(seams, vec![[0, 1]], "seams store normalised and sorted");
}

#[test]
fn seam_clear_is_idempotent() {
    let mut d = cube_doc();
    d.seams = uv::seam_mark(&d, &uv::SeamMark { edges: vec![[0, 1], [1, 2]] }).unwrap();
    // Clearing an unmarked edge is not an error.
    let after = uv::seam_clear(
        &d,
        &uv::SeamClear {
            edges: vec![[0, 1], [4, 5]],
            all: false,
        },
    )
    .unwrap();
    assert_eq!(after, vec![[1, 2]]);
    let all = uv::seam_clear(
        &d,
        &uv::SeamClear {
            edges: vec![],
            all: true,
        },
    )
    .unwrap();
    assert!(all.is_empty());
}

#[test]
fn unwrap_refuses_a_closed_mesh_without_seams() {
    let d = cube_doc();
    let err = uv::unwrap(&d, &uv::Unwrap::default()).unwrap_err();
    assert_eq!(err.code, "UnwrapNoSeams");
}

#[test]
fn uv_chain_on_an_open_grid_is_clean() {
    // An open sheet needs no seams; unwrap -> pack
    // leaves a clean census with UVs in [0, 1].
    let d = grid_doc(false);
    let unwrapped = uv::unwrap(&d, &uv::Unwrap::default()).unwrap();
    let packed = uv::pack(
        &unwrapped,
        &uv::Pack {
            margin: 0.01,
            resolution: 2048,
        },
    )
    .unwrap();
    let (fl, ov, oor) = uv::defect_census(&packed, &[]);
    assert!(fl.is_empty(), "flipped: {fl:?}");
    assert!(ov.is_empty(), "overlaps: {ov:?}");
    assert!(oor.is_empty(), "out of range: {oor:?}");
    for p in &packed.uv {
        assert!((0.0..=1.0).contains(&p[0]) && (0.0..=1.0).contains(&p[1]));
    }
}

#[test]
fn uv_chain_is_deterministic() {
    let run = || {
        let d = grid_doc(false);
        let unwrapped = uv::unwrap(&d, &uv::Unwrap::default()).unwrap();
        uv::pack(
            &unwrapped,
            &uv::Pack {
                margin: 0.01,
                resolution: 2048,
            },
        )
        .unwrap()
        .hash()
    };
    assert_eq!(run(), run());
}

fn flipped_uv_doc() -> MeshDoc {
    // The grid with planar UVs in [0, 0.5]^2, plus a
    // disjoint triangle whose UV winding is reversed
    // — exactly one flipped face, no overlaps, nothing
    // out of range (the triangle's UVs sit in their
    // own region).
    let mut d = grid_doc(false);
    for (i, p) in d.positions.iter().enumerate() {
        d.uv[i] = [p[0] / 4.0, p[1] / 4.0];
    }
    let base = d.positions.len() as u32;
    d.positions
        .extend([[5.0, 5.0, 0.0], [6.0, 5.0, 0.0], [5.0, 6.0, 0.0]]);
    // UV winding reversed against the position
    // winding: (0.6, 0.6), (0.6, 0.9), (0.9, 0.6).
    d.uv.extend([[0.6, 0.6], [0.6, 0.9], [0.9, 0.6]]);
    d.mask.extend([0.0, 0.0, 0.0]);
    for _ in 0..3 {
        d.weights.push(vec![SkinWeight {
            bone: 0,
            weight: 1.0,
        }]);
    }
    d.faces.push(vec![base, base + 1, base + 2]);
    d
}

#[test]
fn repair_cures_a_flipped_face_it_is_handed() {
    let d = flipped_uv_doc();
    let (fl, _, _) = uv::defect_census(&d, &[]);
    assert!(!fl.is_empty(), "fixture must start flipped");
    // Not handed: refused by name.
    let err = uv::repair(
        &d,
        &uv::UvRepair {
            fixes: vec![],
            overlap_groups: vec![],
        },
    )
    .unwrap_err();
    assert_eq!(err.code, "UnlistedDefectClass");
    // Handed: cured, census clean.
    let (out, report) = uv::repair(
        &d,
        &uv::UvRepair {
            fixes: vec!["flipped".to_string()],
            overlap_groups: vec![],
        },
    )
    .unwrap();
    assert!(report.flipped > 0);
    let (fl2, _, _) = uv::defect_census(&out, &[]);
    assert!(fl2.is_empty(), "flips remain after repair: {fl2:?}");
    out.validate().unwrap();
}

#[test]
fn repair_refuses_an_unknown_fix_name() {
    let d = flipped_uv_doc();
    let err = uv::repair(
        &d,
        &uv::UvRepair {
            fixes: vec!["smooth".to_string()],
            overlap_groups: vec![],
        },
    )
    .unwrap_err();
    assert_eq!(err.code, "UnknownRepairFix");
}

#[test]
fn repair_cures_out_of_range_uvs() {
    let mut d = grid_doc(false);
    for (i, p) in d.positions.iter().enumerate() {
        d.uv[i] = [p[0] / 2.0 + 2.0, p[1] / 2.0];
    }
    let (_, _, oor) = uv::defect_census(&d, &[]);
    assert!(!oor.is_empty());
    let (out, _) = uv::repair(
        &d,
        &uv::UvRepair {
            fixes: vec!["out_of_range".to_string()],
            overlap_groups: vec![],
        },
    )
    .unwrap();
    let (_, _, oor2) = uv::defect_census(&out, &[]);
    assert!(oor2.is_empty(), "out-of-range remains: {oor2:?}");
}

// ---------- document / op-log integration ----------

#[test]
fn seams_change_the_hash_and_stay_out_of_old_payloads() {
    let plain = cube_doc();
    let mut seamed = cube_doc();
    seamed.seams = vec![[0, 1]];
    assert_ne!(plain.hash(), seamed.hash());
    let plain_json = serde_json::to_string(&plain).unwrap();
    assert!(
        !plain_json.contains("seams"),
        "an unseamed document must serialise exactly as before Step 3"
    );
    let seamed_json = serde_json::to_string(&seamed).unwrap();
    assert!(seamed_json.contains("seams"));
    // A pre-Step-3 payload (no seams key) parses with
    // empty seams and the same hash.
    let back: MeshDoc = serde_json::from_str(&plain_json).unwrap();
    assert!(back.seams.is_empty());
    assert_eq!(back.hash(), plain.hash());
}

#[test]
fn step3_op_log_resumes_to_the_same_hash() {
    let mut stack = stack_with(sphere_doc(300, "resume"));
    stack
        .execute(&Command::RepairMergeDuplicates(repair::MergeDuplicates {
            epsilon: 0.0,
        }))
        .unwrap();
    stack
        .execute(&Command::RetopoBegin(retopo::Begin {
            source_level: None,
            name: None,
        }))
        .unwrap();
    stack
        .execute(&Command::RetopoQuadPatch(retopo::QuadPatch {
            cols: 8,
            rows: 5,
            open: false,
        }))
        .unwrap();
    stack.execute(&Command::RetopoProject).unwrap();
    stack
        .execute(&Command::RetopoCommit(retopo::Commit {
            max_verts: Some(8000),
            min_quad_ratio: Some(0.5),
        }))
        .unwrap();
    let hash = stack.doc_hash();
    let log = stack.op_log_text();
    let resumed = MeshStack::resume(&log).unwrap();
    assert_eq!(resumed.doc_hash(), hash);
}

#[test]
fn gate_fixtures_run_clean() {
    // The gate (a)/(b)/(c) bench paths execute
    // end-to-end (numbers are the measure bin's
    // business; this leg pins that they run and that
    // the head gate's own budgets hold).
    let (mut stack, head) = torogao_phase3::bench::run_head_sculpt().unwrap();
    assert!(
        head.symmetry_max_divergence <= head.symmetry_budget,
        "symmetry {} over budget {}",
        head.symmetry_max_divergence,
        head.symmetry_budget
    );
    assert_eq!(head.replay_identical, head.replays);
    let (retopo_doc, report) = torogao_phase3::bench::run_retopo(&mut stack).unwrap();
    assert_eq!(report.vertices, 3522);
    assert!((report.quad_ratio - 0.9556).abs() < 0.001);
    assert_eq!(report.manifold_bad_edges, 0);
    assert_eq!(report.a10_bone_census_diff, 0);
    assert!(report.a10_max_angle_error_deg <= 2.0);
    let uv = torogao_phase3::bench::run_uv_task(
        &retopo_doc,
        &torogao_phase3::bench::head_uv_seams(),
    )
    .unwrap();
    assert_eq!(uv.flipped_faces, 0);
    assert_eq!(uv.overlapping_pairs, 0);
    // Density budgets under the re-derived per-region
    // leg (Owner ruling 2026-12-26) are verdicts of
    // record in the parity ledger, not pins here: on
    // this single-region head subject the face leg
    // reads 5.15 px/mm against the 8 px/mm budget —
    // NOT PASS, recorded in the ledger with its
    // dated strike of the own-atlas convention. This
    // test pins the measured region readings (the
    // coded own-atlas fields are retained in the
    // report for continuity of record).
    // Readings re-pinned 2026-12-26 (gap item 9
    // follow-on, the collapsed-chart cure): the
    // unwrap now restores world scale per chart, so
    // the subject's charts sit at one uniform scale
    // and the face and minimum readings coincide at
    // the subject's isometric level, 5.1498 (ratio
    // 1.0000008); before the cure they read 5.0351 /
    // 4.9165 (ratio 1.169) on LSCM pin-scale spread.
    // Readings re-pinned 2026-12-27 (multi-atlas per
    // region, Owner ruling 2026-12-27): the bench
    // route now allocates the subject's region the
    // atlases its surface requires at the 8 px/mm
    // target — ceil((8/5.1498)^2) = 3 — and the
    // extended measure reads the isometric level
    // against the total allocated texels:
    // 5.1498 x sqrt(3) = 8.9197, at or past the
    // budget for the first time on this subject.
    // The one-atlas level stands above as the
    // record of what the capacity cost.
    assert!(
        (uv.face_density_region - 8.9197).abs() < 0.01,
        "face region density {}",
        uv.face_density_region
    );
    assert!(
        (uv.min_density_region - 8.9197).abs() < 0.01,
        "min region density {}",
        uv.min_density_region
    );
    assert!(
        uv.density_ratio_region <= 4.0,
        "region ratio {}",
        uv.density_ratio_region
    );
    assert!(uv.distortion_mean <= 0.25, "mean {}", uv.distortion_mean);
    assert!(uv.distortion_p95 <= 1.0, "p95 {}", uv.distortion_p95);
}

#[test]
fn region_density_matches_the_per_region_derivation() {
    // Hand-computed: a chart of 20,736 mm^2 world
    // area embedded at uv area 0.01 (of the unit
    // square) in a region whose charts total 0.04
    // uv area:
    // d = 2048 x sqrt(0.01 / 20_736) / sqrt(0.04)
    //   = 2048 x 0.000694 / 0.2 = 7.111 px/mm.
    let d = torogao_phase3::bench::region_density(0.01, 20_736.0, 0.04);
    assert!((d - 7.1111).abs() < 0.01, "region density {d}");
    // A crushed chart (same uv share, 100x the world
    // area) reads 10x lower: the measure prices texel
    // stretch, where the coded own-atlas figure priced
    // bounding-box size.
    let crushed = torogao_phase3::bench::region_density(0.01, 2_073_600.0, 0.04);
    assert!((d / crushed - 10.0).abs() < 0.01, "crush ratio {}", d / crushed);
    // Degenerate inputs read zero, never NaN.
    assert_eq!(torogao_phase3::bench::region_density(0.0, 100.0, 0.04), 0.0);
    assert_eq!(torogao_phase3::bench::region_density(0.01, 0.0, 0.04), 0.0);
    assert_eq!(torogao_phase3::bench::region_density(0.01, 100.0, 0.0), 0.0);
}

#[test]
fn region_density_is_invariant_under_common_rescaling() {
    // A different pack outcome applies a common
    // rescale to every chart: region uv areas and the
    // region total scale together and the reading
    // does not move. (Placement, rotation and order
    // never enter the formula at all.)
    let d = torogao_phase3::bench::region_density(0.013, 51_200.0, 0.31);
    let d2 = torogao_phase3::bench::region_density(0.013 * 6.25, 51_200.0, 0.31 * 6.25);
    assert!((d - d2).abs() <= d * 1e-6, "rescaled {d} vs {d2}");
}

// ---------- projection cleanup (2026-12-26) ----------

/// A sharp cone (apex at the origin, opening downward)
/// as a retopo source, and a target already lying on
/// it in the post-projection state the cleanup exists
/// for: two grid rows collapsed onto the apex point
/// (the many-to-one landing a patch cell makes on a
/// convex vertex), over two healthy flank rows.
fn spike_source() -> MeshDoc {
    let mut positions = vec![[0.0, 0.0, 0.0]];
    let mut faces = Vec::new();
    let n = 8usize;
    for i in 0..n {
        let th = 2.0 * std::f32::consts::PI * i as f32 / n as f32;
        positions.push([0.72 * th.cos(), -1.0, 0.72 * th.sin()]);
    }
    for i in 0..n {
        let a = 1 + i as u32;
        let b = 1 + ((i + 1) % n) as u32;
        faces.push(vec![0, b, a]);
    }
    // Base fan (normal -Y) so the source is closed.
    positions.push([0.0, -1.0, 0.0]);
    let c = positions.len() as u32 - 1;
    for i in 0..n {
        let a = 1 + i as u32;
        let b = 1 + ((i + 1) % n) as u32;
        faces.push(vec![c, a, b]);
    }
    doc("spike", positions, faces)
}

/// Blocker 1 (torogao form): the target's apex rows
/// are zero-area faces as they stand; the flank bands
/// are healthy. Pre-cure commit_checks listed
/// DegenerateFaces on such a target; the projection
/// cleanup contracts the collapsed rows away and
/// keeps the healthy bands, deterministically.
#[test]
fn retopo_projection_cleanup_contracts_spike_collapse() {
    let source = spike_source();
    // 4 rows x 8: rows 0-1 at the apex, row 2 on the
    // flank at y=-0.5 (radius 0.36), row 3 at y=-0.9
    // (radius 0.648) — the cone's own surface points.
    let mut positions = Vec::new();
    for _ in 0..16 {
        positions.push([0.0, 0.0, 0.0]);
    }
    for (y, r) in [(-0.5f32, 0.36f32), (-0.9, 0.648)] {
        for i in 0..8 {
            let th = 2.0 * std::f32::consts::PI * i as f32 / 8.0;
            positions.push([r * th.cos(), y, r * th.sin()]);
        }
    }
    let mut faces = Vec::new();
    for band in 0..3u32 {
        for i in 0..8u32 {
            let a = band * 8 + i;
            let b = band * 8 + (i + 1) % 8;
            faces.push(vec![a, b, b + 8, a + 8]);
        }
    }
    let target = doc("grid", positions, faces);
    let out = retopo::project_target(&source, &target).expect("project");
    assert!(!out.faces.is_empty(), "cleanup dropped every face");
    for f in &out.faces {
        assert!(torogao_phase3::doc::face_area(&out, f) > 0.0,
            "zero-area face survived projection cleanup: {f:?}");
    }
    let failing = retopo::commit_checks(&out, &retopo::Commit {
        max_verts: None, min_quad_ratio: None,
    });
    assert!(!failing.iter().any(|e| e.starts_with("DegenerateFaces")),
        "commit still refuses on degenerates: {failing:?}");
    // Deterministic: the same projection cleans to the
    // same document.
    let out2 = retopo::project_target(&source, &target).expect("project again");
    assert_eq!(out.positions, out2.positions);
    assert_eq!(out.faces, out2.faces);
}

/// The head-cage chain at bench density carries no
/// DegenerateFaces refusal after the cleanup (the
/// full-body form of this chain refused with 180).
#[test]
fn retopo_head_cage_chain_has_no_degenerate_refusal() {
    let source = torogao_phase3::bench::head_cage();
    let patched = retopo::quad_patch(&source, "t", &retopo::QuadPatch {
        cols: 64, rows: 48, open: false,
    }).expect("quad patch");
    let relaxed = retopo::relax_target(&source, &patched, &retopo::Relax {
        iterations: 2, strength: 1.0,
    }).expect("relax");
    let failing = retopo::commit_checks(&relaxed, &retopo::Commit {
        max_verts: Some(34_000), min_quad_ratio: None,
    });
    assert!(!failing.iter().any(|e| e.starts_with("DegenerateFaces")),
        "degenerate refusal on the head-cage chain: {failing:?}");
}
