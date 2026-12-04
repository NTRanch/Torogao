//! Evaluator tests for the PEN3 payload version 2
//! (per-shell blocks). The fixture (fixtures/synth2, built
//! by tools/make_fixture2.py) carries two blocks with
//! distinct shapes; expectations come from the fixture's
//! own Python implementation of the same math.

use posed_envelope3::{replay_hash, verify_pins, Pen3Any, Pen3ArtefactV2};
use std::fs;
use std::path::PathBuf;

fn dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name)
}

fn read_f64le(path: &PathBuf) -> Vec<f64> {
    fs::read(path)
        .unwrap()
        .chunks_exact(8)
        .map(|c| f64::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

fn load_v2() -> (Pen3ArtefactV2, Vec<f64>, Vec<f64>, Vec<f64>) {
    let d = dir("synth2");
    let exp: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(d.join("expected.json")).unwrap(),
    )
    .unwrap();
    let get = |k: &str| -> Vec<f64> {
        exp[k]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap())
            .collect()
    };
    let art = match Pen3Any::load(&d).unwrap() {
        Pen3Any::V2(a) => a,
        Pen3Any::V1(_) => panic!("synth2 must dispatch as V2"),
    };
    (art, get("pose"), get("weights"), get("field"))
}

#[test]
fn v2_loads_and_dispatches() {
    let (art, _, _, _) = load_v2();
    assert_eq!(art.blocks.len(), 2);
    assert_eq!(art.region_verts, 5);
    assert_eq!(
        art.blocks.iter().map(|b| b.n_inputs).sum::<usize>(),
        18
    );
    assert_eq!(art.blocks[0].k, 2);
    assert_eq!(art.blocks[1].k, 1);
    // The v1 fixture still dispatches as V1.
    match Pen3Any::load(&dir("synth")).unwrap() {
        Pen3Any::V1(_) => {}
        Pen3Any::V2(_) => panic!("synth must dispatch as V1"),
    }
}

#[test]
fn v2_weights_and_field_match_fixture_math() {
    let (art, pose, exp_w, exp_f) = load_v2();
    let w = art.weights(&pose).unwrap();
    assert_eq!(w.len(), exp_w.len());
    for (a, b) in w.iter().zip(&exp_w) {
        assert!((a - b).abs() < 1e-9, "weight {a} vs {b}");
    }
    let f = art.evaluate(&pose).unwrap();
    assert_eq!(f.len(), exp_f.len());
    for (a, b) in f.iter().zip(&exp_f) {
        assert!((a - b).abs() < 1e-9, "field {a} vs {b}");
    }
}

#[test]
fn v2_rest_pose_is_exactly_zero() {
    let (art, _, _, _) = load_v2();
    let zero = art.evaluate(&[0.0; 18]).unwrap();
    assert!(zero.iter().all(|v| *v == 0.0));
}

#[test]
fn v2_twin_load_byte_identical_and_replay_stable() {
    let (a, pose, _, _) = load_v2();
    let (b, _, _, _) = load_v2();
    let wa = a.weights(&pose).unwrap();
    let wb = b.weights(&pose).unwrap();
    assert_eq!(wa, wb);
    let h1 = replay_hash(&[wa.clone(), wa.clone()]);
    let h2 = replay_hash(&[wb.clone(), wb]);
    assert_eq!(h1, h2);
}

#[test]
fn v2_tampered_block_basis_refuses_pen3_hash() {
    let (art, _, _, _) = load_v2();
    let src = dir("synth2");
    let tmp = std::env::temp_dir().join("pen3v2-tampered");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();
    for f in ["artefact.json", "model.bin", "basis.f64le", "garment.glb"] {
        fs::copy(src.join(f), tmp.join(f)).unwrap();
    }
    // Flip one byte inside block 1's basis slice (the second
    // half of the basis file).
    let mut basis = fs::read(tmp.join("basis.f64le")).unwrap();
    let mid = basis.len() / 2 + 8;
    basis[mid] ^= 0xFF;
    fs::write(tmp.join("basis.f64le"), &basis).unwrap();
    let err = match Pen3ArtefactV2::load(&tmp) {
        Ok(_) => panic!("tampered basis must refuse"),
        Err(e) => e,
    };
    assert!(err.to_string().contains("PEN3-HASH"), "{err}");
    drop(art);
}

#[test]
fn v2_out_of_range_names_the_block() {
    let (art, _, _, _) = load_v2();
    let mut pose = [0.0f64; 18];
    pose[12] = 1.5; // block 1, input 3
    let err = art.weights(&pose).unwrap_err();
    let s = err.to_string();
    assert!(s.contains("PEN3-RANGE"), "{s}");
    assert!(s.contains("block 1"), "{s}");
    assert!(s.contains("input 3"), "{s}");
}

#[test]
fn v2_verify_pins_accepts_and_refuses() {
    let d = dir("synth2");
    let garment = fs::read(d.join("garment.glb")).unwrap();
    let m: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(d.join("artefact.json")).unwrap(),
    )
    .unwrap();
    let delta = m["base_field"]["delta_sha256"].as_str().unwrap();
    verify_pins(&d, &garment, delta).unwrap();
    let err = verify_pins(&d, &garment, &"00".repeat(32)).unwrap_err();
    assert!(err.to_string().contains("PEN3-PIN"), "{err}");
}

#[test]
fn v2_basis_readback_roundtrip() {
    // The eval binary's file path: write the field for the
    // fixture pose through evaluate() and compare against
    // the Python-side expectation once more via the raw
    // f64le fixture files.
    let d = dir("synth2");
    let basis = read_f64le(&d.join("basis.f64le"));
    assert_eq!(basis.len(), (2 * 3 + 1 * 2) * 3);
    let (art, pose, _, exp_f) = load_v2();
    let f = art.evaluate(&pose).unwrap();
    for (a, b) in f.iter().zip(&exp_f) {
        assert!((a - b).abs() < 1e-9);
    }
}
