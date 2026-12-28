//! make-fixture: build the synthetic posed-envelope/3 fixture
//! artefact under fixtures/synth/ (R=4, k=2, H=4) and the expected
//! weights/field for one witness pose, computed with the SPEC.md
//! arithmetic. Synthetic test vectors only — no character data.
//! Re-running reproduces the fixture byte-exactly.
//!
//! Rust port of tools/make_fixture.py (KC8 class-4 conversion);
//! output is byte-identical to the Python original, verified
//! against captured ground truth. Usage: make-fixture [out-dir]
//! (default: <crate>/tools/../fixtures/synth, the Python tool's
//! own path expression).

use posed_envelope3::pyjson::{dump_pyjson, py_float};
use posed_envelope3::sha256::sha256;
use serde_json::{json, Value};
use std::path::PathBuf;

const R: usize = 4;
const K: usize = 2;
const H: usize = 4;
const NIN: usize = 9;
const FDIM: usize = 27;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn expand(x: &[f64; NIN]) -> Vec<f64> {
    let u: Vec<f64> = x.to_vec(); // SCALE is all 1.0
    let mut out = u.clone();
    out.extend(u.iter().map(|v| v.powi(3)));
    out.extend(u.iter().map(|v| (std::f64::consts::PI * v).sin()));
    out
}

fn weights(x: &[f64; NIN], w1: &[f64], w2: &[f64]) -> Vec<f64> {
    let feats = expand(x);
    let h: Vec<f64> = (0..H)
        .map(|j| {
            (0..FDIM)
                .map(|i| feats[i] * w1[i * H + j])
                .sum::<f64>()
                .tanh()
        })
        .collect();
    (0..K)
        .map(|c| (0..H).map(|j| h[j] * w2[j * K + c]).sum())
        .collect()
}

fn pack_f64(vals: &[f64]) -> Vec<u8> {
    vals.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn main() {
    let out_dir: PathBuf = match std::env::args().nth(1) {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(format!(
            "{}/tools/../fixtures/synth",
            env!("CARGO_MANIFEST_DIR")
        )),
    };
    let out_display = out_dir.display().to_string();
    std::fs::create_dir_all(&out_dir).expect("create fixture dir");

    let lo = [-1.0f64; NIN];
    let hi = [1.0f64; NIN];
    let scale = [1.0f64; NIN];
    let w1: Vec<f64> = (0..FDIM)
        .flat_map(|i| (0..H).map(move |j| ((i * 7 + j * 13) % 11) as i64 - 5))
        .map(|v| v as f64 * 0.05)
        .collect();
    let w2: Vec<f64> = (0..H)
        .flat_map(|j| (0..K).map(move |c| ((j * 5 + c * 3) % 7) as i64 - 3))
        .map(|v| v as f64 * 0.11)
        .collect();
    let basis: Vec<f64> = (0..K)
        .flat_map(|c| (0..R * 3).map(move |v| ((c * 12 + v) % 9) as i64 - 4))
        .map(|v| v as f64 * 0.001)
        .collect();
    let pose: [f64; NIN] = [0.1, -0.2, 0.05, 0.0, 0.3, -0.1, 0.02, 0.0, -0.04];

    let basis_bytes = pack_f64(&basis);
    let basis_sha = hex(&sha256(&basis_bytes));
    let mut mb: Vec<u8> = Vec::new();
    mb.extend_from_slice(b"PEN3");
    for v in [1u32, R as u32, K as u32, H as u32, NIN as u32] {
        mb.extend_from_slice(&v.to_le_bytes());
    }
    mb.extend_from_slice(&(FDIM as u32).to_le_bytes());
    for arr in [lo, hi, scale] {
        mb.extend_from_slice(&pack_f64(&arr));
    }
    mb.extend_from_slice(&pack_f64(&w1));
    mb.extend_from_slice(&pack_f64(&w2));
    mb.extend_from_slice(&sha256(&basis_bytes));
    let model_sha = hex(&sha256(&mb));
    let garment = b"SYNTHETIC-GARMENT-FIXTURE";
    let garment_sha = hex(&sha256(garment));
    let delta_sha = hex(&sha256(b"SYNTHETIC-DELTA-FIXTURE"));

    std::fs::write(out_dir.join("basis.f64le"), &basis_bytes).expect("write basis");
    std::fs::write(out_dir.join("model.bin"), &mb).expect("write model");
    std::fs::write(out_dir.join("garment.glb"), garment).expect("write garment");

    let manifest: Value = json!({
        "format": "posed-envelope/3",
        "garment_glb_sha256": garment_sha,
        "base_field": {"format": "posed-envelope/2", "delta_sha256": delta_sha},
        "region": {"vertex_count": R, "indices": [10, 20, 30, 40]},
        "chain": ["jointA", "jointB", "jointC"],
        "inputs": (0..9).map(|i| format!("in{i}")).collect::<Vec<_>>(),
        "fitted_states": ["worn"],
        "scenes": [],
        "model": {"payload": "PEN3", "version": 1, "k": K,
                  "hidden": H, "feature_dim": FDIM, "w1_seed": 0,
                  "ridge_lambda": 0.0, "basis_sha256": basis_sha,
                  "model_sha256": model_sha},
        "fit": {"demands": 0, "support_vertices": R,
                "oracle_max_delta_m": 0.0, "ladder": [],
                "chosen_k": K, "weight_ranges": [[-1.0, 1.0], [-1.0, 1.0]],
                "max_delta_m": 0.0, "field_rmse_m": 0.0},
        "envelope": null,
    });
    // Python wrote this file with json.dump and no trailing newline.
    std::fs::write(out_dir.join("artefact.json"), dump_pyjson(&manifest))
        .expect("write artefact.json");

    let w = weights(&pose, &w1, &w2);
    let field: Vec<f64> = (0..R * 3)
        .map(|v| (0..K).map(|c| w[c] * basis[c * R * 3 + v]).sum())
        .collect();
    std::fs::write(out_dir.join("expected-weights.f64le"), pack_f64(&w)).expect("write weights");
    std::fs::write(out_dir.join("expected-field.f64le"), pack_f64(&field)).expect("write field");
    let pose_txt = pose
        .iter()
        .map(|v| py_float(*v))
        .collect::<Vec<_>>()
        .join(" ")
        + "\n";
    std::fs::write(out_dir.join("pose.txt"), pose_txt).expect("write pose");
    println!("fixture written: {out_display}");
}
