//! Chapter 3 (skins + animation + the TEXCOORD_1 cure) gate
//! tests: synthetic skin and animation round-trips authored
//! through the DSL, the real Solenne fixture imported AS-IS
//! (UV0+UV1, texCoord set 1 occlusion, 108 morphs, 54-joint
//! skin), planted refusal controls, and the skin-cleared
//! observation discipline.

use torogao_model::export::{unit_from, write_glb};
use torogao_model::import::load_glb;
use torogao_model::material::Material;
use torogao_model::mesh::{Mesh, check_invariants};
use torogao_model::skin::{AnimPath, AnimTarget, AnimValues};
use torogao_model::texture::TextureRef;
use torogao_model::tx::Session;

fn approx(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

/// A session with a 3-joint skeleton and a box bound to it,
/// its top face painted to the middle joint.
fn skinned_session() -> Session {
    let mut session = Session::new();
    session
        .eval_script(
            "skeleton(\"rig\", [(\"root\", \"\", (0, 0, 0)), (\"spine\", \"root\", (0, 1, 0)), (\"tip\", \"spine\", (0, 1, 0))])\n\
             p = box(1, 2, 1)\n\
             skin(\"p\", skeleton=\"rig\")\n\
             p = p | paint_weight(joint=\"spine\", w=1.0, faces=\"top\")\n",
        )
        .expect("author skinned part");
    session
}

// ----------------------------------------------------------------
// (a) Synthetic skin round-trip.
// ----------------------------------------------------------------

#[test]
fn synthetic_skin_round_trip() {
    let session = skinned_session();
    let doc = session.document();
    assert_eq!(doc.skeletons().len(), 1);
    assert_eq!(doc.skeletons()[0].name, "rig");
    assert_eq!(doc.skeletons()[0].joints.len(), 3);
    let part = doc.part("p").expect("part p");
    assert_eq!(part.skin, Some(0));
    let joints = part.joints.clone().expect("joint rows");
    let weights = part.skin_weights.clone().expect("weight rows");
    assert_eq!(joints.len(), part.verts.len());
    assert_eq!(weights.len(), part.verts.len());
    let bound = weights
        .iter()
        .filter(|r| r.iter().any(|w| *w != 0.0))
        .count();
    let unbound = weights.len() - bound;
    assert!(bound > 0, "the painted top face binds vertices");
    assert!(unbound > 0, "the rest of the box starts unbound");
    assert!(check_invariants(&part).ok());

    let unit = unit_from("m").unwrap();
    let out1 = write_glb(
        &[("p", part.as_ref())],
        &unit,
        doc.images(),
        doc.samplers(),
        doc.skeletons(),
        doc.animations(),
    )
    .expect("export skinned part");
    let s1 = load_glb(&out1).expect("re-import");
    assert_eq!(s1.skeletons.len(), 1, "one skeleton returns");
    let skel = &s1.skeletons[0];
    assert_eq!(skel.name, "rig");
    assert_eq!(skel.joints.len(), 3);
    let names: Vec<&str> = skel.joints.iter().map(|j| j.name.as_str()).collect();
    assert_eq!(names, vec!["root", "spine", "tip"]);
    let parents: Vec<Option<u32>> = skel.joints.iter().map(|j| j.parent).collect();
    assert_eq!(parents, vec![None, Some(0), Some(1)]);
    for (ji, want) in [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.0, 0.0]]
        .iter()
        .enumerate()
    {
        for k in 0..3 {
            assert!(
                approx(skel.joints[ji].translation[k], want[k], 1e-9),
                "joint {ji} translation axis {k}: {} vs {want:?}",
                skel.joints[ji].translation[k]
            );
        }
        assert!(
            skel.joints[ji].inverse_bind.is_some(),
            "joint {ji} carries a computed inverse bind matrix after the round trip"
        );
    }
    assert_eq!(s1.parts.len(), 1);
    let back = &s1.parts[0].1;
    assert_eq!(back.skin, Some(0));
    assert_eq!(
        back.joints.as_ref(),
        Some(&joints),
        "joint rows census-equal"
    );
    assert_eq!(
        back.skin_weights.as_ref(),
        Some(&weights),
        "weight rows census-equal"
    );
    // Second export byte-identical (F-C).
    let refs2: Vec<(&str, &Mesh)> = s1.parts.iter().map(|(n, m)| (n.as_str(), m)).collect();
    let out2 = write_glb(
        &refs2,
        &unit,
        &s1.images,
        &s1.samplers,
        &s1.skeletons,
        &s1.animations,
    )
    .expect("second export");
    assert_eq!(out1, out2, "second export byte-identical");
}

// ----------------------------------------------------------------
// (b) Synthetic animation round-trip: one joint TRS channel,
// one morph-weights channel, authored via the DSL.
// ----------------------------------------------------------------

#[test]
fn synthetic_animation_round_trip() {
    let mut session = Session::new();
    session
        .eval_script(
            "skeleton(\"rig\", [(\"root\", \"\", (0, 0, 0)), (\"spine\", \"root\", (0, 1, 0))])\n\
             p = box(1, 1, 1)\n\
             posed = box(1, 1, 1) | move(0.25, 0, 0)\n\
             p = p | add_target(\"Smile\", from=posed)\n\
             animate(\"wave\", [\n\
               ((\"joint\", \"rig\", \"spine\"), \"rotation\", [0.0, 1.0], [(0, 0, 0, 1), (0, 0, 0.2588190451, 0.9659258263)]),\n\
               ((\"morph\", \"p\"), \"weights\", [0.0, 1.0], [[0.0], [1.0]])\n\
             ])\n",
        )
        .expect("author animation");
    let doc = session.document();
    assert_eq!(doc.animations().len(), 1);
    assert_eq!(doc.animations()[0].channels.len(), 2);
    let part = doc.part("p").expect("part p");
    let unit = unit_from("m").unwrap();
    let out1 = write_glb(
        &[("p", part.as_ref())],
        &unit,
        doc.images(),
        doc.samplers(),
        doc.skeletons(),
        doc.animations(),
    )
    .expect("export animated scene");
    let s1 = load_glb(&out1).expect("re-import");
    assert_eq!(s1.animations.len(), 1, "one animation returns");
    let anim = &s1.animations[0];
    assert_eq!(anim.name, "wave");
    assert_eq!(anim.channels.len(), 2, "two channels return");
    let rot = &anim.channels[0];
    assert_eq!(
        rot.target,
        AnimTarget::Joint("rig".to_string(), "spine".to_string())
    );
    assert_eq!(rot.path, AnimPath::Rotation);
    assert_eq!(rot.times, vec![0.0, 1.0]);
    match &rot.values {
        AnimValues::Quats(qs) => {
            assert_eq!(qs.len(), 2);
            assert!(
                approx(f64::from(qs[1][2]), 0.2588190451, 1e-5),
                "quat z survives"
            );
            assert!(
                approx(f64::from(qs[1][3]), 0.9659258263, 1e-5),
                "quat w survives"
            );
        }
        other => panic!("rotation channel must carry quats, got {other:?}"),
    }
    let wch = &anim.channels[1];
    assert_eq!(wch.target, AnimTarget::MorphWeights("p".to_string()));
    assert_eq!(wch.path, AnimPath::Weights);
    assert_eq!(wch.weight_count, 1);
    match &wch.values {
        AnimValues::Scalars(v) => assert_eq!(v, &vec![0.0, 1.0]),
        other => panic!("weights channel must carry scalars, got {other:?}"),
    }
    let refs2: Vec<(&str, &Mesh)> = s1.parts.iter().map(|(n, m)| (n.as_str(), m)).collect();
    let out2 = write_glb(
        &refs2,
        &unit,
        &s1.images,
        &s1.samplers,
        &s1.skeletons,
        &s1.animations,
    )
    .expect("second export");
    assert_eq!(out1, out2, "second export byte-identical");
}

// ----------------------------------------------------------------
// (c) The real Solenne fixture, AS-IS.
// ----------------------------------------------------------------

#[test]
fn solenne_fixture_imports_as_is_with_skin() {
    let path = std::env::var("TOROGAO_CH3_REAL_GLB").unwrap_or_else(|_| {
        format!(
            "{}/.local/share/pax/solenne-20261222/ao-adoption-20261202/solenne_flip_successor.glb",
            std::env::var("HOME").unwrap_or_default()
        )
    });
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|e| panic!("real fixture {path} must be readable: {e}"));
    // The Chapter 3 success criterion: the file imports
    // AS-IS — no adapted copy.
    let s1 = load_glb(&bytes).expect("Solenne fixture imports as-is");
    assert_eq!(s1.parts.len(), 8, "eight mesh nodes become parts");
    assert!(
        s1.parts.iter().all(|(_, m)| m.uvs1.is_some()),
        "every part carries TEXCOORD_1"
    );
    assert!(
        s1.parts.iter().any(|(_, m)| m
            .materials
            .iter()
            .any(|mat| mat.occlusion_map.is_some_and(|t| t.tex_coord == 1))),
        "the texCoord set 1 occlusion slots are present"
    );
    let total_targets: usize = s1.parts.iter().map(|(_, m)| m.targets.len()).sum();
    assert_eq!(total_targets, 108, "108 morph targets across parts");

    // Skin census.
    assert_eq!(s1.skeletons.len(), 1, "one skeleton");
    let skel = &s1.skeletons[0];
    assert_eq!(skel.name, "Armature");
    assert_eq!(skel.joints.len(), 54, "54 joints");
    let roots: Vec<&str> = skel
        .joints
        .iter()
        .filter(|j| j.parent.is_none())
        .map(|j| j.name.as_str())
        .collect();
    assert_eq!(roots, vec!["mixamorig:Hips"], "one root joint, the hips");
    assert!(
        skel.joints.iter().all(|j| j.inverse_bind.is_some()),
        "every joint carries its inverse bind matrix"
    );
    for (name, m) in &s1.parts {
        assert_eq!(m.skin, Some(0), "{name} is bound to the skeleton");
        let weights = m.skin_weights.as_ref().expect("weight rows");
        assert_eq!(
            weights.len(),
            m.verts.len(),
            "{name} weights parallel verts"
        );
        let bound = weights
            .iter()
            .filter(|r| r.iter().any(|w| *w != 0.0))
            .count();
        assert!(bound > 0, "{name} has bound vertices (got 0)");
        // The skin data itself is lawful; the fixture's
        // pre-existing geometric failures (degenerate faces,
        // open edges, winding, volume sign — ordinary
        // game-asset properties) are not this chapter's
        // concern and are the only invariant failures
        // allowed here.
        let report = check_invariants(m);
        assert!(
            report.failures.iter().all(|f| f.contains("degenerate")
                || f.contains("shared by")
                || f.contains("wound the same way")
                || f.contains("signed volume")),
            "{name} has non-geometric invariant failures: {:?}",
            report.failures
        );
    }

    // Export -> import census equality on the skin data,
    // then a byte-identical second export.
    let unit = unit_from("m").unwrap();
    let refs: Vec<(&str, &Mesh)> = s1.parts.iter().map(|(n, m)| (n.as_str(), m)).collect();
    let out1 = write_glb(
        &refs,
        &unit,
        &s1.images,
        &s1.samplers,
        &s1.skeletons,
        &s1.animations,
    )
    .expect("export fixture scene");
    let s2 = load_glb(&out1).expect("re-export imports");
    assert_eq!(s2.skeletons.len(), 1);
    let skel2 = &s2.skeletons[0];
    assert_eq!(skel2.name, skel.name);
    assert_eq!(skel2.joints.len(), skel.joints.len());
    for (j1, j2) in skel.joints.iter().zip(skel2.joints.iter()) {
        assert_eq!(j1.name, j2.name, "joint names census-equal");
        assert_eq!(j1.parent, j2.parent, "joint parents census-equal");
        for k in 0..3 {
            assert!(
                approx(j1.translation[k], j2.translation[k], 1e-6),
                "joint {} translation axis {k}",
                j1.name
            );
        }
        let (a, b) = (j1.inverse_bind.expect("ibm"), j2.inverse_bind.expect("ibm"));
        for i in 0..16 {
            assert!(
                approx(a[i], b[i], 1e-3),
                "joint {} inverse bind element {i}: {} vs {}",
                j1.name,
                a[i],
                b[i]
            );
        }
    }
    assert_eq!(s1.parts.len(), s2.parts.len());
    for ((n1, m1), (_, m2)) in s1.parts.iter().zip(s2.parts.iter()) {
        assert_eq!(m1.skin, m2.skin, "{n1} skin binding");
        assert_eq!(m1.joints, m2.joints, "{n1} joint rows census-equal");
        let (w1, w2) = (
            m1.skin_weights.as_ref().expect("weights"),
            m2.skin_weights.as_ref().expect("weights"),
        );
        assert_eq!(w1.len(), w2.len(), "{n1} weight row count");
        for (vi, (r1, r2)) in w1.iter().zip(w2.iter()).enumerate() {
            for k in 0..4 {
                assert!(
                    approx(f64::from(r1[k]), f64::from(r2[k]), 1e-5),
                    "{n1} vertex {vi} weight {k}: {} vs {}",
                    r1[k],
                    r2[k]
                );
            }
        }
    }
    let refs2: Vec<(&str, &Mesh)> = s2.parts.iter().map(|(n, m)| (n.as_str(), m)).collect();
    let out2 = write_glb(
        &refs2,
        &unit,
        &s2.images,
        &s2.samplers,
        &s2.skeletons,
        &s2.animations,
    )
    .expect("second export");
    assert_eq!(out1, out2, "second export byte-identical");
}

// ----------------------------------------------------------------
// (d) Planted controls.
// ----------------------------------------------------------------

#[test]
fn control_weight_row_sum_refused() {
    let session = skinned_session();
    let doc = session.document();
    let part = doc.part("p").expect("part p");
    let mut bad = (*part).clone();
    bad.skin_weights.as_mut().expect("weights")[0] = [1.5, 0.0, 0.0, 0.0];
    let report = check_invariants(&bad);
    assert!(!report.ok(), "invariant gate rejects the row");
    assert!(
        report.failures.iter().any(|f| f.contains("sums to 1.5")),
        "failure names the sum: {:?}",
        report.failures
    );
    let unit = unit_from("m").unwrap();
    let err = write_glb(
        &[("p", &bad)],
        &unit,
        &[],
        &[],
        doc.skeletons(),
        doc.animations(),
    )
    .expect_err("export validation must refuse the corrupt row");
    assert!(
        err.to_string().contains("sums to"),
        "refusal names it: {err}"
    );
}

#[test]
fn control_joint_index_out_of_range_refused() {
    let session = skinned_session();
    let doc = session.document();
    let part = doc.part("p").expect("part p");
    let mut bad = (*part).clone();
    bad.joints.as_mut().expect("joints")[0] = [99, 0, 0, 0];
    let unit = unit_from("m").unwrap();
    let err = write_glb(
        &[("p", &bad)],
        &unit,
        &[],
        &[],
        doc.skeletons(),
        doc.animations(),
    )
    .expect_err("export validation must refuse the joint index");
    assert!(
        err.to_string().contains("joint index 99"),
        "refusal names the index: {err}"
    );
}

#[test]
fn control_animation_unknown_target_refused() {
    let mut session = Session::new();
    let err = session
        .eval_script(
            "p = box(1, 1, 1)\n\
             animate(\"x\", [((\"part\", \"nope\"), \"translation\", [0.0, 1.0], [(0, 0, 0), (1, 0, 0)])])\n",
        )
        .expect_err("a channel to an unknown part must refuse");
    assert!(
        err.to_string().contains("unknown part 'nope'"),
        "refusal names the target: {err}"
    );
}

#[test]
fn control_animation_non_increasing_times_refused() {
    let mut session = Session::new();
    let err = session
        .eval_script(
            "p = box(1, 1, 1)\n\
             animate(\"x\", [((\"part\", \"p\"), \"translation\", [0.5, 0.5], [(0, 0, 0), (1, 0, 0)])])\n",
        )
        .expect_err("equal key times must refuse");
    assert!(
        err.to_string().contains("strictly increasing"),
        "refusal names the cause: {err}"
    );
}

#[test]
fn control_texcoord1_slot_without_uvs1_refused() {
    let mut mesh = Mesh::box_at([1.0, 1.0, 1.0], [0.0, 0.0, 0.0]);
    assert!(mesh.uvs1.is_none(), "the box carries no second UV set");
    mesh.materials.push(Material {
        name: "occ".to_string(),
        occlusion_map: Some(TextureRef {
            image: 0,
            tex_coord: 1,
            sampler: None,
        }),
        ..Material::default()
    });
    for f in &mut mesh.faces {
        f.mat = Some(0);
    }
    let unit = unit_from("m").unwrap();
    let err = write_glb(&[("p", &mesh)], &unit, &[], &[], &[], &[])
        .expect_err("a texCoord set 1 slot without uvs1 must refuse at export");
    assert!(
        err.to_string().contains("texCoord set 1"),
        "refusal names the set: {err}"
    );
}

#[test]
fn control_skin_cleared_observation_on_topology_op() {
    let mut session = skinned_session();
    let report = session
        .eval_script("p = p | shell(0.1)\n")
        .expect("shell applies");
    assert!(
        report
            .observations
            .iter()
            .any(|o| o.contains("skin-cleared")),
        "the clear is reported, never silent: {:?}",
        report.observations
    );
    let doc = session.document();
    let part = doc.part("p").expect("part p");
    assert!(part.skin.is_none(), "the binding is gone");
    assert!(part.joints.is_none() && part.skin_weights.is_none());
}

#[test]
fn control_paint_weight_partial_refused() {
    let mut session = skinned_session();
    let err = session
        .eval_script("p = p | paint_weight(joint=\"tip\", w=0.5, faces=\"top\")\n")
        .expect_err("v1 hard assignment refuses a partial weight");
    assert!(
        err.to_string().contains("hard assignment"),
        "refusal names the discipline: {err}"
    );
}

#[test]
fn control_uv_set1_lifecycle() {
    let mut session = Session::new();
    // uv_transform on set 1 of a mesh without TEXCOORD_1
    // refuses by name.
    let err = session
        .eval_script("q = box(1, 1, 1) | uv_transform(scale=2, set=1)\n")
        .expect_err("set 1 transform without the set must refuse");
    assert!(
        err.to_string().contains("UV set 1"),
        "refusal names the set: {err}"
    );
    // uv_project with set=1 creates TEXCOORD_1 and leaves
    // set 0 absent.
    session
        .eval_script("q = box(1, 1, 1) | uv_project(\"box\", set=1)\n")
        .expect("project set 1");
    let doc = session.document();
    let part = doc.part("q").expect("part q");
    assert!(part.uvs.is_none(), "set 0 untouched");
    assert_eq!(
        part.uvs1.as_ref().map(Vec::len),
        Some(part.verts.len()),
        "set 1 created, parallel to verts"
    );
}
