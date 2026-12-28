//! pose-measure — the measurement half of the rig engine's
//! pose test (the stills half of tools/rig-engine/pose_render.py
//! stays with the named native-stills gap; the script is NOT
//! deleted).
//!
//! Measures each requested morph's vertex displacement from
//! the gated artefact's GLB morph targets — the authored
//! delta: max |target| over the `_Body` mesh, times the
//! applied weight — and writes the same result.json the
//! engine reads (`{"measured": [...]}`), so the measurement
//! no longer needs a Blender run. A morph the artefact does
//! not carry is reported with `missing: true` and zero
//! displacement, exactly as the script reports it.
//!
//! Usage: pose-measure <char.glb> <morphs.json> <result.json>
//! morphs.json: [{"name": "Fac_Mth_Smile", "weight": 1.0}, ...]

use std::process::ExitCode;

use serde_json::{Value, json};
use torogao_meshfit::glb::GlbDocument;

fn fail(msg: &str) -> ExitCode {
    eprintln!("pose-measure: {msg}");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 3 {
        return fail("usage: pose-measure <char.glb> <morphs.json> <result.json>");
    }
    let bytes = match std::fs::read(&args[0]) {
        Ok(b) => b,
        Err(e) => return fail(&format!("cannot read {}: {e}", args[0])),
    };
    let doc = match GlbDocument::parse(&bytes) {
        Ok(d) => d,
        Err(e) => return fail(&format!("cannot parse {}: {e}", args[0])),
    };
    let morphs_text = match std::fs::read_to_string(&args[1]) {
        Ok(t) => t,
        Err(e) => return fail(&format!("cannot read {}: {e}", args[1])),
    };
    let morphs: Value = match serde_json::from_str(&morphs_text) {
        Ok(v) => v,
        Err(e) => return fail(&format!("morphs file does not parse: {e}")),
    };
    let morph_list = match morphs.as_array() {
        Some(a) => a.clone(),
        None => return fail("morphs file is not an array"),
    };

    // The Body mesh: the mesh whose name ends in `_Body`,
    // mirroring the script's object pick.
    let meshes = doc.json.get("meshes").and_then(Value::as_array);
    let body = meshes.and_then(|list| {
        list.iter().find(|m| {
            m.get("name")
                .and_then(Value::as_str)
                .is_some_and(|n| n.ends_with("_Body"))
        })
    });
    let body = match body {
        Some(b) => b.clone(),
        None => return fail("artefact carries no _Body mesh"),
    };
    let target_names: Vec<String> = body
        .get("extras")
        .and_then(|e| e.get("targetNames"))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let targets = body
        .get("primitives")
        .and_then(Value::as_array)
        .and_then(|prims| prims.first())
        .and_then(|prim| prim.get("targets"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut measured = Vec::new();
    for m in &morph_list {
        let name = m.get("name").and_then(Value::as_str).unwrap_or("");
        let weight = m.get("weight").and_then(Value::as_f64).unwrap_or(0.0);
        let row = match target_names.iter().position(|n| n == name) {
            Some(ti) => {
                let accessor = targets
                    .get(ti)
                    .and_then(|t| t.get("POSITION"))
                    .and_then(Value::as_u64);
                let maxd = match accessor {
                    Some(acc) => match doc.accessor_vec3(acc as usize) {
                        Ok(deltas) => deltas
                            .iter()
                            .map(|d| {
                                ((d[0] as f64).powi(2)
                                    + (d[1] as f64).powi(2)
                                    + (d[2] as f64).powi(2))
                                .sqrt()
                            })
                            .fold(0.0f64, f64::max),
                        Err(e) => return fail(&format!("cannot read target {name}: {e}")),
                    },
                    None => return fail(&format!("target {name} has no POSITION accessor")),
                };
                json!({"name": name, "weight": weight,
                       "max_displacement_m": maxd * weight.abs()})
            }
            None => json!({"name": name, "weight": weight,
                           "max_displacement_m": 0.0, "missing": true}),
        };
        measured.push(row);
    }

    let out = json!({"measured": measured});
    let text = match serde_json::to_string(&out) {
        Ok(t) => t,
        Err(e) => return fail(&format!("cannot serialize result: {e}")),
    };
    if let Err(e) = std::fs::write(&args[2], text) {
        return fail(&format!("cannot write {}: {e}", args[2]));
    }
    println!("MEASURE_JSON {out}");
    ExitCode::SUCCESS
}
