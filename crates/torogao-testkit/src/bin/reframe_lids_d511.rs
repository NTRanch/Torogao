//! D-511 governed rig change: the eyelid re-frame.
//! Rust port of `fixtures/phase-f-gates/reframe_lids_d511.py`.
//! See that file's header (kept in git history) for the measured
//! evidence: every ParamEyeRoll keyform dy on the UpperLidL /
//! UpperLidR parts is shifted by -DELTA, payload surgery only,
//! refusing any file whose payload JSON does not round-trip
//! byte-identically, and refusing a file not in the pre-frame
//! state (it cannot be applied twice).
//!
//! Usage: reframe-lids-d511 <inx-file> [<inx-file> ...]

use serde_json::Value;
use torogao_testkit::{be32, get, pyjson, sha256_bytes};

const DELTA: f64 = 2.1422;
const PRE_FRAME_DY: [f64; 5] = [0.0, 0.7, 1.6, 2.7, 3.3];
const LID_NAMES: [&str; 2] = ["UpperLidL", "UpperLidR"];

fn fail(msg: &str) -> ! {
    eprintln!("AssertionError: {msg}");
    std::process::exit(1);
}

fn check(cond: bool, msg: &str) {
    if !cond {
        fail(msg);
    }
}

fn load_payload(raw: &[u8]) -> (Value, Vec<u8>) {
    check(raw.len() >= 12 && &raw[0..8] == b"TRNSRTS\0", "bad magic");
    let payload_len = be32(&raw[8..12]) as usize;
    let payload_raw = &raw[12..12 + payload_len];
    let payload: Value = match serde_json::from_slice(payload_raw) {
        Ok(v) => v,
        Err(e) => fail(&format!("payload json: {e}")),
    };
    let tail = raw[12 + payload_len..].to_vec();
    check(
        pyjson::dumps_compact(&payload).as_bytes() == payload_raw,
        "payload JSON does not round-trip byte-identically",
    );
    (payload, tail)
}

fn lid_node_uuids(payload: &Value) -> Vec<Value> {
    fn walk(node: &Value, found: &mut Vec<(String, Value)>) {
        let name = get(node, "name");
        if let Value::String(n) = name {
            if LID_NAMES.contains(&n.as_str()) {
                found.push((n.clone(), get(node, "uuid").clone()));
            }
        }
        if let Value::Array(children) = get(node, "children") {
            for child in children {
                walk(child, found);
            }
        }
    }
    let mut found = Vec::new();
    walk(get(payload, "nodes"), &mut found);
    let mut names: Vec<&str> = found.iter().map(|(n, _)| n.as_str()).collect();
    names.sort();
    check(
        names == LID_NAMES.to_vec(),
        &format!("lid nodes not found: {names:?}"),
    );
    found.iter().map(|(_, u)| u.clone()).collect()
}

/// Python `round(x, 9)` (round-half-even at 9 decimal places).
fn round9(x: f64) -> f64 {
    (x * 1e9).round_ties_even() / 1e9
}

fn shift_keyforms(binding: &mut Value, delta: f64) -> Vec<f64> {
    let mut dys = Vec::new();
    let values = binding
        .get_mut("values")
        .and_then(|v| v.as_array_mut())
        .unwrap_or_else(|| fail("binding values"));
    for keyform in values.iter_mut() {
        let mut keyform_dys: Vec<f64> = Vec::new();
        for y_point in keyform.as_array_mut().unwrap_or_else(|| fail("keyform")) {
            for vertex in y_point.as_array_mut().unwrap_or_else(|| fail("y_point")) {
                let va = vertex.as_array_mut().unwrap_or_else(|| fail("vertex"));
                check(
                    va[0].as_f64() == Some(0.0),
                    &format!("lid coupling is not pure-vertical: {va:?}"),
                );
                let y = va[1].as_f64().unwrap_or_else(|| fail("vertex y")) - delta;
                va[1] = serde_json::json!(y);
                let r = round9(y);
                if !keyform_dys.contains(&r) {
                    keyform_dys.push(r);
                }
            }
        }
        check(
            keyform_dys.len() == 1,
            &format!("keyform vertices disagree in dy: {keyform_dys:?}"),
        );
        dys.push(keyform_dys[0]);
    }
    dys
}

fn first_dys(binding: &Value) -> Vec<f64> {
    torogao_testkit::arr(get(binding, "values"))
        .iter()
        .map(|keyform| keyform[0][0][1].as_f64().unwrap_or(f64::NAN))
        .collect()
}

fn reframe(path: &str) {
    let raw = std::fs::read(path).unwrap_or_else(|e| fail(&format!("read {path}: {e}")));
    let before = sha256_bytes(&raw);
    let (mut payload, tail) = load_payload(&raw);
    let uuids = lid_node_uuids(&payload);
    let params = payload
        .get_mut("param")
        .and_then(|p| p.as_array_mut())
        .unwrap_or_else(|| fail("param"));
    let roll = params
        .iter_mut()
        .find(|p| get(p, "name") == &Value::String("ParamEyeRoll".into()))
        .unwrap_or_else(|| fail("ParamEyeRoll not found"));
    let bindings = roll
        .get_mut("bindings")
        .and_then(|b| b.as_array_mut())
        .unwrap_or_else(|| fail("bindings"));
    let mut targets: Vec<&mut Value> = bindings
        .iter_mut()
        .filter(|b| uuids.contains(get(b, "node")))
        .collect();
    check(
        targets.len() == 2,
        &format!("expected 2 lid bindings, found {}", targets.len()),
    );
    for binding in &targets {
        let dys = first_dys(binding);
        check(
            dys.len() == PRE_FRAME_DY.len()
                && dys
                    .iter()
                    .zip(PRE_FRAME_DY)
                    .all(|(dy, want)| (dy - want).abs() < 1e-9),
            &format!("{path}: lid keyforms not in the pre-frame state: {dys:?}"),
        );
    }
    let mut shifted = Vec::new();
    for binding in &mut targets {
        shifted.push(shift_keyforms(binding, DELTA));
    }
    let payload_bytes = pyjson::dumps_compact(&payload);
    let mut out = Vec::new();
    out.extend_from_slice(b"TRNSRTS\0");
    out.extend_from_slice(&(payload_bytes.len() as u32).to_be_bytes());
    out.extend_from_slice(payload_bytes.as_bytes());
    out.extend_from_slice(&tail);
    // Re-verify the written form before it lands.
    let (check_payload, _) = load_payload(&out);
    let roll_after = torogao_testkit::arr(get(&check_payload, "param"))
        .iter()
        .find(|p| get(p, "name") == &Value::String("ParamEyeRoll".into()))
        .unwrap_or_else(|| fail("ParamEyeRoll not found after"));
    for binding in torogao_testkit::arr(get(roll_after, "bindings")) {
        if uuids.contains(get(binding, "node")) {
            let dys = first_dys(binding);
            let want: Vec<f64> = PRE_FRAME_DY.iter().map(|dy| dy - DELTA).collect();
            check(
                dys.iter().zip(&want).all(|(dy, w)| (dy - w).abs() < 1e-9),
                &format!("{dys:?}"),
            );
        }
    }
    std::fs::write(path, &out).unwrap_or_else(|e| fail(&format!("write {path}: {e}")));
    let after = sha256_bytes(&out);
    let name = std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string());
    let pre: Vec<String> = PRE_FRAME_DY.iter().map(|d| pyjson::py_float(*d)).collect();
    let post: Vec<String> = shifted[0]
        .iter()
        .map(|d| pyjson::py_float((d * 1e4).round_ties_even() / 1e4))
        .collect();
    println!("{name}: dy [{}] -> [{}]", pre.join(", "), post.join(", "));
    println!(
        "  sha256 {}... -> {}... ({} -> {} bytes)",
        &before[..16],
        &after[..16],
        raw.len(),
        out.len()
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    check(
        args.len() > 1,
        "usage: reframe_lids_d511.py <inx-file> [...]",
    );
    for arg in &args[1..] {
        reframe(arg);
    }
}
