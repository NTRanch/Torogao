//! Chapter 2 (morph targets + deform stages) gate tests:
//! synthetic DSL round-trip, the morph carry/clear table,
//! hand-computed deform expectations, planted refusal
//! controls, and the real Solenne fixture morph gate.

use torogao_model::export::{unit_from, write_glb};
use torogao_model::import::load_glb;
use torogao_model::mesh::{Mesh, MorphTarget, check_invariants};
use torogao_model::ops;
use torogao_model::prims::Axis;
use torogao_model::tx::Session;

fn targeted_box() -> Mesh {
    let base = Mesh::box_at([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]);
    let posed = base.scaled([2.0, 1.0, 1.0]);
    ops::add_target(&base, &posed, "Wide").expect("author target")
}

fn approx(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn vert_at(mesh: &Mesh, p: [f64; 3]) -> [f64; 3] {
    mesh.verts
        .iter()
        .find(|v| approx(v[0], p[0]) && approx(v[1], p[1]) && approx(v[2], p[2]))
        .copied()
        .unwrap_or_else(|| panic!("no vertex at {p:?}"))
}

fn has_vert(mesh: &Mesh, p: [f64; 3]) -> bool {
    mesh.verts
        .iter()
        .any(|v| approx(v[0], p[0]) && approx(v[1], p[1]) && approx(v[2], p[2]))
}

// ----------------------------------------------------------------
// Synthetic round-trip through the DSL (the dual surface).
// ----------------------------------------------------------------

#[test]
fn synthetic_dsl_morph_round_trip() {
    let mut session = Session::new();
    let report = session
        .eval_script(
            "base = box(2, 2, 2)\n\
             wide = box(2, 2, 2) | scale(2, 1, 1)\n\
             tall = box(2, 2, 2) | scale(1, 2, 1)\n\
             p = base | add_target(\"Wide\", from=wide) | add_target(\"Tall\", from=tall) \
             | set_weight(\"Wide\", 0.25) | set_weight(\"Tall\", 1)\n",
        )
        .unwrap_or_else(|e| panic!("script should evaluate: {e}"));
    let obs = report.observations.join("\n");
    assert!(
        obs.contains("MORPH[Wide=0.25,Tall=1]"),
        "inspect census shows targets + weights: {obs}"
    );
    let doc = session.document();
    let part = doc.part("p").expect("part p");
    assert_eq!(part.targets.len(), 2);
    assert_eq!(part.weights, vec![0.25, 1.0]);
    // Vertex 6 of box_at is (1, 1, 1): Wide delta (1,0,0),
    // Tall delta (0,1,0).
    assert_eq!(part.targets[0].pos_deltas[6], [1.0, 0.0, 0.0]);
    assert_eq!(part.targets[1].pos_deltas[6], [0.0, 1.0, 0.0]);
    assert!(check_invariants(&part).ok());

    let unit = unit_from("m").unwrap();
    let bytes1 = write_glb(&[("p", &part)], &unit, &[], &[]);
    let scene = load_glb(&bytes1).expect("first import");
    assert_eq!(scene.parts.len(), 1);
    let back = &scene.parts[0].1;
    assert_eq!(
        back.targets
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Wide", "Tall"],
        "target names survive in order"
    );
    assert_eq!(back.weights, vec![0.25, 1.0], "weights survive");
    // Census equality per target: the multiset of
    // (position, delta) pairs is the data; weld order is an
    // export artefact.
    for (orig, got) in part.targets.iter().zip(back.targets.iter()) {
        let mut a: Vec<([u32; 3], [u32; 3])> = part
            .verts
            .iter()
            .zip(orig.pos_deltas.iter())
            .map(|(p, d)| {
                (
                    [p[0] as f32, p[1] as f32, p[2] as f32].map(f32::to_bits),
                    d.map(f32::to_bits),
                )
            })
            .collect();
        let mut b: Vec<([u32; 3], [u32; 3])> = back
            .verts
            .iter()
            .zip(got.pos_deltas.iter())
            .map(|(p, d)| {
                (
                    [p[0] as f32, p[1] as f32, p[2] as f32].map(f32::to_bits),
                    d.map(f32::to_bits),
                )
            })
            .collect();
        a.sort_unstable();
        b.sort_unstable();
        assert_eq!(
            a, b,
            "target '{}' (position, delta) census equal",
            orig.name
        );
    }
    let refs: Vec<(&str, &Mesh)> = scene.parts.iter().map(|(n, m)| (n.as_str(), m)).collect();
    let bytes2 = write_glb(&refs, &unit, &scene.images, &scene.samplers);
    assert_eq!(bytes1, bytes2, "second export is byte-identical (F-C)");
}

// ----------------------------------------------------------------
// Morph carry/clear table, as implemented.
// ----------------------------------------------------------------

#[test]
fn morph_carry_clear_table() {
    let mesh = targeted_box();
    // Vertex 6 = (1,1,1); Wide delta there is (1,0,0).
    assert_eq!(mesh.targets[0].pos_deltas[6], [1.0, 0.0, 0.0]);
    // move: deltas are directions, unchanged.
    let moved = mesh.translated([5.0, 0.0, 0.0]);
    assert_eq!(moved.targets[0].pos_deltas[6], [1.0, 0.0, 0.0]);
    // scale: deltas scale per axis.
    let scaled = mesh.scaled([2.0, 1.0, 1.0]);
    assert_eq!(scaled.targets[0].pos_deltas[6], [2.0, 0.0, 0.0]);
    // rot 90 deg about Z: delta (1,0,0) -> (0,1,0).
    let rotated = ops::rotate(&mesh, 0.0, 0.0, 90.0).unwrap();
    let d = rotated.targets[0].pos_deltas[6];
    assert!(approx(f64::from(d[0]), 0.0) && approx(f64::from(d[1]), 1.0));
    // mirror X: delta x negates.
    let mirrored = ops::mirror(&mesh, Axis::X).unwrap();
    assert_eq!(mirrored.targets[0].pos_deltas[6], [-1.0, 0.0, 0.0]);
    // merge with matching name sets concatenates.
    let merged = ops::merge(&[mesh.clone(), mesh.clone()]).unwrap();
    assert_eq!(merged.targets.len(), 1);
    assert_eq!(merged.targets[0].pos_deltas.len(), 16);
    // merge with a target-less mesh refuses by name.
    let bare = Mesh::box_at([1.0, 1.0, 1.0], [9.0, 0.0, 0.0]);
    let err = ops::merge(&[mesh.clone(), bare]).expect_err("mismatched merge refuses");
    assert!(err.to_string().contains("name sets differ"), "{err}");
    // merge with a different name refuses by name.
    let other = {
        let base = Mesh::box_at([2.0, 2.0, 2.0], [5.0, 0.0, 0.0]);
        let posed = base.scaled([1.0, 2.0, 1.0]);
        ops::add_target(&base, &posed, "Tall").unwrap()
    };
    let err = ops::merge(&[mesh.clone(), other]).expect_err("different names refuse");
    assert!(err.to_string().contains("name sets differ"), "{err}");
    // Topology ops clear.
    let edges: std::collections::BTreeSet<(u32, u32)> = mesh.edge_map().keys().copied().collect();
    assert!(
        ops::bevel(&mesh, &edges, 0.1, 1)
            .unwrap()
            .targets
            .is_empty()
    );
    assert!(ops::shell(&mesh, 0.2, false).unwrap().targets.is_empty());
    assert!(ops::subsurf(&mesh, 1).unwrap().targets.is_empty());
    let top: std::collections::BTreeSet<usize> = torogao_model::selector::resolve_faces(
        &mesh,
        &torogao_model::Selector::Faces(torogao_model::selector::FaceDir::Top),
    )
    .unwrap();
    assert!(
        torogao_model::document::extrude_faces(&mesh, &top, 0.5)
            .unwrap()
            .targets
            .is_empty()
    );
    assert!(
        ops::inset_faces(&mesh, &top, 0.1, 0.0)
            .unwrap()
            .targets
            .is_empty()
    );
}

#[test]
fn morph_clear_is_reported_in_observations() {
    let mut session = Session::new();
    let report = session
        .eval_script(
            "posed = box(2, 2, 2) | scale(2, 1, 1)\n\
             p = box(2, 2, 2) | add_target(\"Wide\", from=posed) | bevel(all, 0.1)\n",
        )
        .unwrap_or_else(|e| panic!("script should evaluate: {e}"));
    let obs = report.observations.join("\n");
    assert!(
        obs.contains("morph-cleared: stage 'bevel'"),
        "the clear is reported, never silent: {obs}"
    );
}

#[test]
fn drop_target_and_weight_materialisation() {
    let mut mesh = targeted_box();
    assert!(mesh.weights.is_empty(), "weights start implicit-zero");
    mesh = ops::set_weight(&mesh, "Wide", 0.5).unwrap();
    assert_eq!(mesh.weights, vec![0.5]);
    mesh = ops::drop_target(&mesh, "Wide").unwrap();
    assert!(mesh.targets.is_empty() && mesh.weights.is_empty());
}

// ----------------------------------------------------------------
// Deform stages: hand-computed expectations.
// ----------------------------------------------------------------

fn bar() -> Mesh {
    // x, y in +/-0.2; z in 0..2.
    Mesh::box_at([0.4, 0.4, 2.0], [0.0, 0.0, 1.0])
}

#[test]
fn bend_hand_computed() {
    let out = ops::bend(&bar(), Axis::Z, 90.0, Some(0.0)).unwrap();
    // Far end (z=2) reaches the full 90 degrees about the
    // pivot line (z=0, x=0): (0.2, y, 2) -> (2, y, -0.2);
    // (-0.2, y, 2) -> (2, y, 0.2).
    assert!(has_vert(&out, [2.0, 0.2, -0.2]), "verts: {:?}", out.verts);
    assert!(has_vert(&out, [2.0, 0.2, 0.2]));
    // The base ring (z=0) is unchanged.
    assert!(has_vert(&out, [0.2, 0.2, 0.0]));
    assert!(check_invariants(&out).ok());
}

#[test]
fn twist_hand_computed() {
    let out = ops::twist(&bar(), Axis::Z, 90.0, Some(0.0), Some(2.0)).unwrap();
    // At z=2 the full 90 degrees: (0.2, 0.2) -> (-0.2, 0.2).
    let v = vert_at(&out, [-0.2, 0.2, 2.0]);
    assert!(approx(v[2], 2.0));
    // At z=0 no rotation.
    assert!(has_vert(&out, [0.2, 0.2, 0.0]));
    assert!(check_invariants(&out).ok());
}

#[test]
fn taper_hand_computed() {
    let out = ops::taper(&bar(), Axis::Z, 1.0, 0.5, Some(0.0), Some(2.0)).unwrap();
    // At z=2 the scale is 0.5: (0.2, 0.2, 2) -> (0.1, 0.1, 2).
    assert!(has_vert(&out, [0.1, 0.1, 2.0]));
    // At z=0 the scale is 1.
    assert!(has_vert(&out, [0.2, 0.2, 0.0]));
    assert!(check_invariants(&out).ok());
}

#[test]
fn deform_stages_via_dsl() {
    let mut session = Session::new();
    session
        .eval_script("p = box(0.4, 0.4, 2) | move(0, 0, 1) | twist(z, 90, from=0, to=2) | taper(z, 1, 0.5, from=0, to=2)")
        .unwrap_or_else(|e| panic!("deform script evaluates: {e}"));
    let part = session.document().part("p").unwrap();
    assert!(check_invariants(&part).ok());
}

// ----------------------------------------------------------------
// Planted controls.
// ----------------------------------------------------------------

#[test]
fn control_add_target_count_mismatch_refuses() {
    let base = Mesh::box_at([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]);
    let posed = ops::subsurf(&base, 1).unwrap();
    let err = ops::add_target(&base, &posed, "X").expect_err("mismatch refuses");
    assert!(err.to_string().contains("vertex-count mismatch"), "{err}");
}

#[test]
fn control_add_target_duplicate_refuses() {
    let mesh = targeted_box();
    let posed = mesh.scaled([3.0, 1.0, 1.0]);
    let err = ops::add_target(&mesh, &posed, "Wide").expect_err("duplicate refuses");
    assert!(err.to_string().contains("already exists"), "{err}");
}

#[test]
fn control_set_weight_unknown_and_range_refuse() {
    let mesh = targeted_box();
    let err = ops::set_weight(&mesh, "Nope", 0.5).expect_err("unknown refuses");
    assert!(
        err.to_string().contains("no morph target named 'Nope'"),
        "{err}"
    );
    let err = ops::set_weight(&mesh, "Wide", 1.5).expect_err("out of range refuses");
    assert!(err.to_string().contains("outside [0, 1]"), "{err}");
    // Via the DSL the refusal rolls the transaction back.
    let mut session = Session::new();
    let err = session
        .eval_script("p = box(1, 1, 1) | set_weight(\"Nope\", 0.5)")
        .expect_err("DSL set_weight on a target-less mesh refuses");
    assert!(err.to_string().contains("no morph target named"), "{err}");
    assert!(session.document().part("p").is_none());
}

#[test]
fn control_deform_on_target_carrying_mesh_refuses() {
    let mesh = targeted_box();
    for err in [
        ops::bend(&mesh, Axis::Z, 45.0, None).expect_err("bend refuses"),
        ops::twist(&mesh, Axis::Z, 45.0, None, None).expect_err("twist refuses"),
        ops::taper(&mesh, Axis::Z, 1.0, 0.5, None, None).expect_err("taper refuses"),
    ] {
        assert!(
            err.to_string().contains("morph target"),
            "refusal names the targets: {err}"
        );
    }
}

#[test]
fn control_corrupt_target_accessor_refuses() {
    let mesh = targeted_box();
    let unit = unit_from("m").unwrap();
    let bytes = write_glb(&[("p", &mesh)], &unit, &[], &[]);
    let jlen = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
    let json = String::from_utf8(bytes[20..20 + jlen].to_vec()).unwrap();
    let marker = "\"targets\":[{\"POSITION\":";
    let at = json.find(marker).expect("export writes targets") + marker.len();
    let num_end = json[at..].find(|c: char| !c.is_ascii_digit()).unwrap() + at;
    let mut json2 = json.clone();
    json2.replace_range(at..num_end, "99");
    let bin = bytes[20 + jlen + 8..].to_vec();
    let mut jb = json2.into_bytes();
    while jb.len() % 4 != 0 {
        jb.push(b' ');
    }
    let total = 12 + 8 + jb.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(jb.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&jb);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    out.extend_from_slice(&bin);
    let err = load_glb(&out).expect_err("corrupt target accessor refuses");
    assert!(err.to_string().contains("accessor 99"), "{err}");
}

#[test]
fn control_invariant_gate_names_bad_targets() {
    let mut mesh = targeted_box();
    mesh.targets.push(MorphTarget {
        name: "Bad".to_string(),
        pos_deltas: vec![[0.0; 3]; 3],
    });
    let report = check_invariants(&mesh);
    assert!(
        report
            .failures
            .iter()
            .any(|f| f.contains("'Bad'") && f.contains("deltas must parallel verts")),
        "gate names the bad target: {:?}",
        report.failures
    );
}

// ----------------------------------------------------------------
// Real fixture morph gate: the Solenne GLB.
// ----------------------------------------------------------------

/// Split a GLB into (json text, bin), mutate the JSON, and
/// rebuild a well-formed container (the Chapter 1 helper).
fn glb_with_json(bytes: &[u8], f: impl Fn(String) -> String) -> Vec<u8> {
    let jlen = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
    let json = String::from_utf8(bytes[20..20 + jlen].to_vec()).unwrap();
    let bin = bytes[20 + jlen + 8..].to_vec();
    let mut json = f(json).into_bytes();
    while json.len() % 4 != 0 {
        json.push(b' ');
    }
    let total = 12 + 8 + json.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&json);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    out.extend_from_slice(&bin);
    out
}

fn effective_weights(m: &Mesh) -> Vec<f32> {
    if m.weights.is_empty() {
        vec![0.0; m.targets.len()]
    } else {
        m.weights.clone()
    }
}

fn target_census(m: &Mesh, ti: usize) -> Vec<([u32; 3], [u32; 3])> {
    let mut v: Vec<([u32; 3], [u32; 3])> = m
        .verts
        .iter()
        .zip(m.targets[ti].pos_deltas.iter())
        .map(|(p, d)| {
            (
                [p[0] as f32, p[1] as f32, p[2] as f32].map(f32::to_bits),
                d.map(f32::to_bits),
            )
        })
        .collect();
    v.sort_unstable();
    v
}

#[test]
fn solenne_morph_gate() {
    let path = std::env::var("TOROGAO_CH2_REAL_GLB").unwrap_or_else(|_| {
        format!(
            "{}/.local/share/pax/solenne-20261222/ao-adoption-20261202/solenne_flip_successor.glb",
            std::env::var("HOME").unwrap_or_default()
        )
    });
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|e| panic!("real fixture {path} must be readable: {e}"));
    // The file as-is still refuses on texCoord set 1 (the
    // Chapter 1 finding; the TEXCOORD_1 cure is Chapter 3's).
    let err = load_glb(&bytes).expect_err("fixture as-is refuses on texCoord set 1");
    assert!(err.to_string().contains("texCoord set 1"), "{err}");
    // The morph gate runs on the same adapted copy discipline
    // as Chapter 1: only the two occlusion texCoord values
    // are set to 0 in the in-test copy.
    let adapted = glb_with_json(&bytes, |j| {
        j.replace("\"texCoord\":1", "\"texCoord\":0")
            .replace("\"texCoord\": 1", "\"texCoord\": 0")
    });
    let s1 = load_glb(&adapted).expect("adapted fixture imports");
    let body = &s1
        .parts
        .iter()
        .find(|(n, _)| n == "Solenne_Body")
        .expect("body part")
        .1;
    assert_eq!(
        body.targets.len(),
        57,
        "57 named Fac_* targets on the face/body mesh"
    );
    assert_eq!(body.targets[0].name, "Fac_Eye_Close");
    assert!(body.targets.iter().any(|t| t.name == "Fac_Mth_Aa"));
    assert!(
        body.targets.iter().all(|t| t.name.starts_with("Fac_")),
        "all body targets are Fac_*"
    );
    assert!(
        body.targets
            .iter()
            .all(|t| t.pos_deltas.len() == body.verts.len()),
        "deltas parallel verts (sparse accessors decoded)"
    );
    assert!(
        body.targets
            .iter()
            .any(|t| t.pos_deltas.iter().any(|d| *d != [0.0; 3])),
        "at least one target carries real (non-zero) deltas"
    );
    let total: usize = s1.parts.iter().map(|(_, m)| m.targets.len()).sum();
    assert_eq!(total, 108, "57 + 30 + 7 + 8 + 6 targets across parts");
    // The body targets' NORMAL deltas were dropped BY NAME.
    assert!(
        s1.notes
            .iter()
            .any(|n| n.contains("NORMAL") && n.contains("dropped")),
        "NORMAL-delta drop is named in the import notes: {:?}",
        s1.notes
    );
    // Export -> import census equality, then byte-identical
    // second export.
    let unit = unit_from("m").unwrap();
    let refs: Vec<(&str, &Mesh)> = s1.parts.iter().map(|(n, m)| (n.as_str(), m)).collect();
    let out1 = write_glb(&refs, &unit, &s1.images, &s1.samplers);
    let s2 = load_glb(&out1).expect("re-export imports");
    assert_eq!(s1.parts.len(), s2.parts.len());
    for ((n1, m1), (n2, m2)) in s1.parts.iter().zip(s2.parts.iter()) {
        assert_eq!(n1, n2);
        assert_eq!(m1.verts.len(), m2.verts.len(), "{n1} verts");
        assert_eq!(
            m1.targets
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>(),
            m2.targets
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>(),
            "{n1} target names"
        );
        assert_eq!(effective_weights(m1), effective_weights(m2), "{n1} weights");
        for ti in 0..m1.targets.len() {
            assert_eq!(
                target_census(m1, ti),
                target_census(m2, ti),
                "{n1} target {ti} census"
            );
        }
    }
    let refs2: Vec<(&str, &Mesh)> = s2.parts.iter().map(|(n, m)| (n.as_str(), m)).collect();
    let out2 = write_glb(&refs2, &unit, &s2.images, &s2.samplers);
    assert_eq!(out1, out2, "second export byte-identical");
}
