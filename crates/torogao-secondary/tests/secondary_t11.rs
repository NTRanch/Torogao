//! T11 synthetic-fixture gates: append-only proof, determinism,
//! wrong-parent refusals (allowed-set and proximity), the planted
//! weight leak, the zero-stiffness probe control, and sidecar
//! validation + round-trip. The fixture is a minimal two-joint-plus
//! -foot GLB built in code; the Solenne trial itself is the lane's
//! CLI run, recorded in T11-SECONDARY-SPRINGS.md.

use serde_json::{Value, json};
use torogao_secondary::author::{author, sha256_hex};
use torogao_secondary::glb::GlbDocument;
use torogao_secondary::plan::{Plan, parse_plan};
use torogao_secondary::probe::{simulate, simulate_kc};
use torogao_secondary::verify::verify;

fn build_fixture() -> Vec<u8> {
    // Vertices: hair lock rings (y 1.35 / 1.20 / 1.05) + cap (1.62),
    // all Head-weighted; skirt rings (y 0.90 / 0.80) around the
    // hips axis, Hips-weighted.
    let mut hair_pos: Vec<f32> = Vec::new();
    for y in [1.35f32, 1.20, 1.05] {
        for (x, z) in [(0.07f32, 0.05f32), (0.09, 0.03), (0.05, 0.07), (0.03, 0.04)] {
            hair_pos.extend_from_slice(&[x, y, z]);
        }
    }
    for (x, z) in [(0.0f32, 0.0f32), (0.05, 0.0), (-0.05, 0.0), (0.0, 0.05)] {
        hair_pos.extend_from_slice(&[x, 1.62, z]);
    }
    let hair_n = hair_pos.len() / 3;
    let mut skirt_pos: Vec<f32> = Vec::new();
    for (y, r) in [(0.95f32, 0.13f32), (0.80, 0.16)] {
        for k in 0..8 {
            let a = k as f32 * std::f32::consts::FRAC_PI_4;
            skirt_pos.extend_from_slice(&[r * a.sin(), y, r * a.cos()]);
        }
    }
    let skirt_n = skirt_pos.len() / 3;

    let mut bin: Vec<u8> = Vec::new();
    let mut views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    let push = |bin: &mut Vec<u8>,
                views: &mut Vec<Value>,
                accessors: &mut Vec<Value>,
                data: &[u8],
                ct: u32,
                ty: &str,
                count: usize|
     -> usize {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let off = bin.len();
        bin.extend_from_slice(data);
        views.push(json!({"buffer": 0, "byteOffset": off, "byteLength": data.len()}));
        accessors.push(
            json!({"bufferView": views.len() - 1, "componentType": ct, "type": ty, "count": count}),
        );
        accessors.len() - 1
    };
    let f32b = |v: &[f32]| v.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<u8>>();
    let hair_pos_acc = push(
        &mut bin,
        &mut views,
        &mut accessors,
        &f32b(&hair_pos),
        5126,
        "VEC3",
        hair_n,
    );
    let hair_j: Vec<u8> = (0..hair_n).flat_map(|_| [1u8, 0, 0, 0]).collect();
    let hair_j_acc = push(
        &mut bin,
        &mut views,
        &mut accessors,
        &hair_j,
        5121,
        "VEC4",
        hair_n,
    );
    let hair_w: Vec<f32> = (0..hair_n).flat_map(|_| [1.0f32, 0.0, 0.0, 0.0]).collect();
    let hair_w_acc = push(
        &mut bin,
        &mut views,
        &mut accessors,
        &f32b(&hair_w),
        5126,
        "VEC4",
        hair_n,
    );
    let skirt_pos_acc = push(
        &mut bin,
        &mut views,
        &mut accessors,
        &f32b(&skirt_pos),
        5126,
        "VEC3",
        skirt_n,
    );
    let skirt_j: Vec<u8> = (0..skirt_n).flat_map(|_| [0u8, 0, 0, 0]).collect();
    let skirt_j_acc = push(
        &mut bin,
        &mut views,
        &mut accessors,
        &skirt_j,
        5121,
        "VEC4",
        skirt_n,
    );
    let skirt_w: Vec<f32> = (0..skirt_n).flat_map(|_| [1.0f32, 0.0, 0.0, 0.0]).collect();
    let skirt_w_acc = push(
        &mut bin,
        &mut views,
        &mut accessors,
        &f32b(&skirt_w),
        5126,
        "VEC4",
        skirt_n,
    );
    // IBM: Hips (0,-1,0), Head (0,-1.5,0), LeftFoot (-0.1,-0.1,0)
    let mut ibm: Vec<f32> = Vec::new();
    for t in [[0.0f32, -1.0, 0.0], [0.0, -1.5, 0.0], [-0.1, -0.1, 0.0]] {
        let mut m = [0.0f32; 16];
        m[0] = 1.0;
        m[5] = 1.0;
        m[10] = 1.0;
        m[15] = 1.0;
        m[12] = t[0];
        m[13] = t[1];
        m[14] = t[2];
        ibm.extend_from_slice(&m);
    }
    let ibm_acc = push(
        &mut bin,
        &mut views,
        &mut accessors,
        &f32b(&ibm),
        5126,
        "MAT4",
        3,
    );

    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [
            {"name": "root", "children": [1, 4, 5]},
            {"name": "mixamorig:Hips", "translation": [0.0, 1.0, 0.0], "children": [2, 3]},
            {"name": "mixamorig:Head", "translation": [0.0, 0.5, 0.0]},
            {"name": "mixamorig:LeftFoot", "translation": [0.1, -0.9, 0.0]},
            {"name": "HairNode", "mesh": 0, "skin": 0},
            {"name": "SkirtNode", "mesh": 1, "skin": 0}
        ],
        "meshes": [
            {"primitives": [{"attributes": {"POSITION": hair_pos_acc, "JOINTS_0": hair_j_acc, "WEIGHTS_0": hair_w_acc}}]},
            {"primitives": [{"attributes": {"POSITION": skirt_pos_acc, "JOINTS_0": skirt_j_acc, "WEIGHTS_0": skirt_w_acc}}]}
        ],
        "skins": [{"joints": [1, 2, 3], "inverseBindMatrices": ibm_acc}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors
    });
    GlbDocument { json: doc, bin }.to_bytes()
}

fn plan_for(source: &[u8]) -> Plan {
    let mut chains = vec![json!({
        "name": "HairLock", "kind": "spring", "region": "hair_lock", "meshes": [0],
        "parent": "mixamorig:Head", "allowed_parents": ["mixamorig:Head"],
        "y_top": 1.45, "segments": 3
    })];
    for k in 0..4 {
        chains.push(json!({
            "name": format!("Skirt{k}"), "kind": "cloth", "region": "skirt_sector", "meshes": [1],
            "parent": "mixamorig:Hips", "allowed_parents": ["mixamorig:Hips"],
            "y_top": 1.05, "sector_index": k, "sector_count": 4, "segments": 2
        }));
    }
    let plan = json!({
        "format": "torogao-secondary-plan/1", "name": "synthetic-t11",
        "source_sha256": sha256_hex(source), "alpha_cap": 0.85, "chains": chains,
        "colliders": [{"name": "col:Hips", "bone": "mixamorig:Hips", "measure_mesh": 1, "axis_to": "mixamorig:Head"}]
    });
    parse_plan(&serde_json::to_vec(&plan).unwrap()).unwrap()
}

#[test]
fn author_then_verify_passes_append_only() {
    let source = build_fixture();
    let plan = plan_for(&source);
    let authored = author(&source, &plan).expect("author");
    let report = verify(&source, &authored.candidate.to_bytes(), &plan).expect("verify");
    assert_eq!(report["verdict"], "PASS");
    assert_eq!(report["orig_joints"], 3);
    assert_eq!(report["candidate_joints"], 3 + 3 + 4 * 2);
    // 12 lock verts + 16 skirt verts reweighted.
    assert_eq!(report["reweighted_vertices"], 28);
    assert_eq!(report["leak_vertices"], 0);
}

#[test]
fn determinism_twin_run_byte_identical() {
    let source = build_fixture();
    let plan = plan_for(&source);
    let a = author(&source, &plan).unwrap();
    let b = author(&source, &plan).unwrap();
    assert_eq!(a.candidate.to_bytes(), b.candidate.to_bytes());
    assert_eq!(a.sidecar_bytes, b.sidecar_bytes);
}

#[test]
fn wrong_parent_refused_by_allowed_set() {
    let source = build_fixture();
    let mut plan = plan_for(&source);
    plan.chains[0].parent = "mixamorig:LeftFoot".to_string();
    let err = author(&source, &plan).expect_err("must refuse");
    assert_eq!(err.code(), "TG-SEC-PARENT-NOT-ALLOWED");
}

#[test]
fn wrong_parent_refused_by_proximity() {
    // The plan itself is corrupted to *allow* the foot; the
    // route's geometric proximity law must still refuse.
    let source = build_fixture();
    let mut plan = plan_for(&source);
    plan.chains[0].parent = "mixamorig:LeftFoot".to_string();
    plan.chains[0].allowed_parents = vec!["mixamorig:LeftFoot".to_string()];
    let err = author(&source, &plan).expect_err("must refuse");
    assert_eq!(err.code(), "TG-SEC-PARENT-PROXIMITY", "got: {err}");
}

#[test]
fn planted_leak_is_caught() {
    let source = build_fixture();
    let plan = plan_for(&source);
    let authored = author(&source, &plan).unwrap();
    let mut cand = authored.candidate.clone();
    // Plant: hair cap vertex 12 (outside the region) gains the
    // first secondary joint at weight 0.1, host reduced to keep
    // the sum — a leak the verifier must name.
    let prim = &cand.json["meshes"][0]["primitives"][0];
    let j_acc = prim["attributes"]["JOINTS_0"].as_u64().unwrap() as usize;
    let w_acc = prim["attributes"]["WEIGHTS_0"].as_u64().unwrap() as usize;
    let mut joints = torogao_secondary::glb::read_ints(&cand, j_acc).unwrap();
    let mut weights = torogao_secondary::glb::read_f32s(&cand, w_acc).unwrap();
    joints[12 * 4 + 1] = 3; // first secondary joint index
    weights[12 * 4 + 1] = 0.1;
    weights[12 * 4] = 0.9;
    let jct = cand.json["accessors"][j_acc]["componentType"]
        .as_u64()
        .unwrap() as u32;
    let jview = cand
        .append_bin(&torogao_secondary::glb::int_bytes(&joints, jct))
        .unwrap();
    let new_j = cand
        .add_accessor(jview, jct, "VEC4", joints.len() / 4)
        .unwrap();
    let wview = cand
        .append_bin(&torogao_secondary::glb::f32_bytes(&weights))
        .unwrap();
    let new_w = cand
        .add_accessor(wview, 5126, "VEC4", weights.len() / 4)
        .unwrap();
    cand.json["meshes"][0]["primitives"][0]["attributes"]["JOINTS_0"] = json!(new_j);
    cand.json["meshes"][0]["primitives"][0]["attributes"]["WEIGHTS_0"] = json!(new_w);
    let err = verify(&source, &cand.to_bytes(), &plan).expect_err("leak must refuse");
    assert_eq!(err.code(), "TG-SEC-VERIFY-LEAK", "got: {err}");
}

#[test]
fn probe_discriminates_stiffness() {
    let rest = [0.07, 1.05, 0.05];
    let pivot = [0.0, 1.5, 0.0];
    let real = simulate(rest, pivot, 8.0, 0.25);
    assert!(
        real.travel_mm > 10.0,
        "derived spring must move, got {}",
        real.travel_mm
    );
    assert!(real.settle_s.is_some(), "derived spring must settle");
    let control = simulate_kc(rest, pivot, 0.0, 0.0);
    assert_eq!(
        control.travel_mm, 0.0,
        "zero-stiffness control must not move"
    );
}

#[test]
fn sidecar_validates_and_round_trips() {
    let source = build_fixture();
    let plan = plan_for(&source);
    let authored = author(&source, &plan).unwrap();
    let report = torogao_format::clip_companions::validate_secondary_sidecar(
        authored.sidecar_bytes.as_bytes(),
    )
    .expect("sidecar validates against the landed GAP-05 surface");
    assert_eq!(report.components, 5);
    assert_eq!(report.bones, 3 + 4 * 2);
    let parsed: Value = serde_json::from_str(&authored.sidecar_bytes).unwrap();
    let again = torogao_format::clip_companions::canonical_bytes(&parsed);
    assert_eq!(
        again, authored.sidecar_bytes,
        "canonical round-trip must be byte-identical"
    );
}

#[test]
fn source_hash_mismatch_refused() {
    let source = build_fixture();
    let mut plan = plan_for(&source);
    plan.source_sha256 = "0".repeat(64);
    let err = author(&source, &plan).expect_err("must refuse");
    assert_eq!(err.code(), "TG-SEC-SOURCE-HASH");
}
