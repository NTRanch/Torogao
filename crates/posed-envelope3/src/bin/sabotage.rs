//! sabotage: planted controls for the G4-P battery.
//!
//! Copies a posed-envelope/3 artefact and corrupts the basis in
//! a way that keeps the artefact internally consistent (hashes
//! re-pinned), so the failure must surface in the census, not
//! at load: the control proves the gate measures the
//! correction's effect, not its bookkeeping.
//!
//!   negate0   negate basis field 0 (wrong-sign plant, §2.2 i)
//!   swap01    swap basis fields 0 and 1 (wrong-weights plant,
//!             §2.2 ii)
//!
//! Rust port of tools/sabotage.py (KC8 class-4 conversion);
//! output is byte-identical to the Python original, verified
//! against captured ground truth.
//! Usage: sabotage <src> <dst> <negate0|swap01>

use posed_envelope3::pyjson::dump_pyjson;
use posed_envelope3::sha256::sha256;
use std::path::Path;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn copy_tree(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).expect("create dst");
    let mut entries: Vec<_> = std::fs::read_dir(src)
        .expect("read src")
        .map(|e| e.expect("dir entry").path())
        .collect();
    entries.sort();
    for p in entries {
        let target = dst.join(p.file_name().expect("file name"));
        if p.is_dir() {
            copy_tree(&p, &target);
        } else {
            std::fs::copy(&p, &target).expect("copy file");
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (src, dst, mode) = (&args[1], &args[2], &args[3]);
    let dst_p = Path::new(dst);
    if dst_p.exists() {
        std::fs::remove_dir_all(dst_p).expect("remove dst");
    }
    copy_tree(Path::new(src), dst_p);

    let man_text = std::fs::read_to_string(dst_p.join("artefact.json")).expect("read manifest");
    let mut man: serde_json::Value = serde_json::from_str(&man_text).expect("parse manifest");
    let r_count = man["region"]["vertex_count"]
        .as_u64()
        .expect("vertex_count") as usize;
    let k = man["model"]["k"].as_u64().expect("k") as usize;

    let raw = std::fs::read(dst_p.join("basis.f64le")).expect("read basis");
    assert_eq!(raw.len(), k * r_count * 3 * 8, "basis size mismatch");
    let mut basis: Vec<f64> = raw
        .chunks(8)
        .map(|c| f64::from_le_bytes(c.try_into().expect("chunk")))
        .collect();
    let field = r_count * 3;
    match mode.as_str() {
        "negate0" => {
            for v in basis[..field].iter_mut() {
                *v = -*v;
            }
        }
        "swap01" => {
            let (a, rest) = basis.split_at_mut(field);
            let (b, _) = rest.split_at_mut(field);
            a.swap_with_slice(b);
        }
        other => {
            eprintln!("unknown mode {other}");
            std::process::exit(1);
        }
    }
    let basis_bytes: Vec<u8> = basis.iter().flat_map(|v| v.to_le_bytes()).collect();
    std::fs::write(dst_p.join("basis.f64le"), &basis_bytes).expect("write basis");
    let basis_sha = hex(&sha256(&basis_bytes));

    let mut raw_model = std::fs::read(dst_p.join("model.bin")).expect("read model");
    assert_eq!(&raw_model[..4], b"PEN3", "model magic");
    let n = raw_model.len();
    raw_model[n - 32..].copy_from_slice(&sha256(&basis_bytes));
    std::fs::write(dst_p.join("model.bin"), &raw_model).expect("write model");
    let model_sha = hex(&sha256(&raw_model));

    man["model"]["basis_sha256"] = serde_json::Value::String(basis_sha.clone());
    man["model"]["model_sha256"] = serde_json::Value::String(model_sha.clone());
    let mut out = dump_pyjson(&man);
    out.push('\n');
    std::fs::write(dst_p.join("artefact.json"), out).expect("write manifest");
    println!("sabotage {mode}: basis {basis_sha} model {model_sha}");
}
