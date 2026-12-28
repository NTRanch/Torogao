//! bake_gate — the E1 bake's GLB-level census gate. Rust
//! conversion of `tools/bake/bake_gate.py` (pure stdlib there,
//! pure std + serde_json here). Censuses a baked GLB and checks
//! the invariants the bake claims:
//!
//! * a skin exists (joint count reported, not assumed);
//! * morph census: Fac_/Cor_ targets present, and NO Body_
//!   target survives (the body is baked into Basis);
//! * asset.extras.creator is present, its record hash matches
//!   the expected record, and its channel colour table carries
//!   the record's hair colour;
//! * the retopo route table hash is recorded.
//!
//! Planted-control note (carried from the Python original):
//! run against a GLB baked without the channel step this gate
//! FAILS on the extras checks — that failure is the control
//! proving the checks bite. The differential fixtures include
//! exactly such a GLB (`tests/gt/bake_bad.glb`).

use std::path::Path;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{py_str, py_str_list};

fn push_check(checks: &mut Vec<Value>, name: &str, ok: bool, detail: String) {
    checks.push(json!({"name": name, "ok": ok, "detail": detail}));
}

fn read_glb_json(path: &Path) -> Result<(Value, Vec<u8>), String> {
    let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if data.len() < 20 || &data[0..4] != b"glTF" {
        return Err("not a GLB".to_string());
    }
    let jlen = u32::from_le_bytes(data[12..16].try_into().unwrap()) as usize;
    let doc: Value =
        serde_json::from_slice(&data[20..20 + jlen]).map_err(|e| format!("GLB JSON chunk: {e}"))?;
    Ok((doc, data))
}

/// Run the gate; returns the report document (the caller prints
/// it and exits 0 iff `report["ok"]` is true, exactly as the
/// Python `main()` did).
pub fn run(glb_path: &Path, record_path: &Path) -> Result<Value, String> {
    let (doc, glb_bytes) = read_glb_json(glb_path)?;
    let record_bytes =
        std::fs::read(record_path).map_err(|e| format!("{}: {e}", record_path.display()))?;
    let record: Value =
        serde_json::from_slice(&record_bytes).map_err(|e| format!("record JSON: {e}"))?;
    let parts = &record["creator"]["parts"];

    let mut checks: Vec<Value> = Vec::new();

    let skins = doc.get("skins").and_then(Value::as_array);
    let joints = skins
        .and_then(|s| s.first())
        .and_then(|s| s["joints"].as_array())
        .map(|j| j.len())
        .unwrap_or(0);
    push_check(
        &mut checks,
        "skin-present",
        joints > 0,
        format!("{joints} joints"),
    );

    let (mut fac, mut cor, mut body, mut other) = (0u64, 0u64, 0u64, 0u64);
    if let Some(meshes) = doc.get("meshes").and_then(Value::as_array) {
        for mesh in meshes {
            let names: Vec<String> = mesh
                .get("extras")
                .and_then(|e| e.get("targetNames"))
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .map(|n| n.as_str().unwrap_or("").to_string())
                        .collect()
                })
                .unwrap_or_default();
            if let Some(prims) = mesh.get("primitives").and_then(Value::as_array) {
                for prim in prims {
                    let n_targets = prim
                        .get("targets")
                        .and_then(Value::as_array)
                        .map(|t| t.len())
                        .unwrap_or(0);
                    for i in 0..n_targets {
                        let name = names.get(i).map(String::as_str).unwrap_or("");
                        if name.starts_with("Fac_") {
                            fac += 1;
                        } else if name.starts_with("Cor_") {
                            cor += 1;
                        } else if name.starts_with("Body_") {
                            body += 1;
                        } else {
                            other += 1;
                        }
                    }
                }
            }
        }
    }
    push_check(
        &mut checks,
        "morphs:face-present",
        fac > 0,
        format!("Fac_ {fac}, Cor_ {cor}"),
    );
    push_check(
        &mut checks,
        "morphs:body-baked-away",
        body == 0,
        format!("Body_ targets {body}"),
    );

    let extras = doc
        .get("asset")
        .and_then(|a| a.get("extras"))
        .and_then(|e| e.get("creator"))
        .filter(|c| !c.is_null());
    push_check(
        &mut checks,
        "extras:creator-present",
        extras.is_some(),
        String::new(),
    );
    if let Some(extras) = extras {
        let mut hasher = Sha256::new();
        hasher.update(&record_bytes);
        let want_hash = format!("{:x}", hasher.finalize());
        push_check(
            &mut checks,
            "extras:record-hash",
            extras.get("record_sha256").and_then(Value::as_str) == Some(want_hash.as_str()),
            format!("{} vs {want_hash}", py_str(extras.get("record_sha256"))),
        );
        let channels = extras.get("channels");
        let hair = channels.and_then(|c| c.get("hair"));
        push_check(
            &mut checks,
            "extras:hair-colour",
            hair == parts.get("hair_colour"),
            format!(
                "hair {} vs record {}",
                py_str(hair),
                py_str(parts.get("hair_colour"))
            ),
        );
        let routes = extras.get("retopo_routes");
        let route_keys: Vec<String> = routes
            .and_then(Value::as_object)
            .map(|m| {
                let mut keys: Vec<String> = m.keys().cloned().collect();
                keys.sort();
                keys
            })
            .unwrap_or_default();
        let routes_ok = extras
            .get("retopo_routes_sha256")
            .map(|v| !v.is_null() && v.as_str() != Some("") && v.as_bool() != Some(false))
            .unwrap_or(false)
            && route_keys.len() >= 4;
        push_check(
            &mut checks,
            "extras:retopo-routes",
            routes_ok,
            format!("routes {}", py_str_list(&route_keys)),
        );
    }

    let ok = checks.iter().all(|c| c["ok"].as_bool().unwrap_or(false));
    let mut hasher = Sha256::new();
    hasher.update(&glb_bytes);
    Ok(json!({
        "glb": glb_path.display().to_string(),
        "glb_sha256": format!("{:x}", hasher.finalize()),
        "joints": joints,
        "morphs": {"Fac_": fac, "Cor_": cor, "Body_": body, "other": other},
        "checks": checks,
        "ok": ok,
    }))
}
