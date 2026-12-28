//! census — a plain GLB census in the fleet A10.2 instrument's
//! shape: joint census, morph census, and the clip census of
//! the glTF animations a GLB carries — per animation, its
//! channels and, per sampler, the key count and the input time
//! span. Rust conversion of
//! `tools/blender/torogao_bench/census.py`.

use std::path::Path;

use serde_json::{Value, json};

fn load(path: &Path) -> Result<(Value, Vec<u8>), String> {
    let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if data.len() < 20 || &data[0..4] != b"glTF" {
        return Err("not a GLB".to_string());
    }
    let jlen = u32::from_le_bytes(data[12..16].try_into().unwrap()) as usize;
    let gltf: Value =
        serde_json::from_slice(&data[20..20 + jlen]).map_err(|e| format!("GLB JSON chunk: {e}"))?;
    let off = 20 + jlen;
    let blen = u32::from_le_bytes(data[off..off + 4].try_into().unwrap()) as usize;
    let binchunk = data[off + 8..off + 8 + blen].to_vec();
    Ok((gltf, binchunk))
}

fn accessor_floats(gltf: &Value, binchunk: &[u8], index: usize) -> Vec<f32> {
    let acc = &gltf["accessors"][index];
    assert!(
        acc["componentType"].as_u64() == Some(5126) && acc["type"].as_str() == Some("SCALAR"),
        "accessor {index} is not a float SCALAR accessor"
    );
    let view = &gltf["bufferViews"][acc["bufferView"].as_u64().unwrap_or(0) as usize];
    let start = view.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize
        + acc.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let count = acc["count"].as_u64().unwrap_or(0) as usize;
    (0..count)
        .map(|i| {
            let at = start + i * 4;
            f32::from_le_bytes(binchunk[at..at + 4].try_into().unwrap())
        })
        .collect()
}

pub fn census_glb(path: &Path) -> Result<Value, String> {
    let (gltf, binchunk) = load(path)?;
    let nodes = gltf["nodes"].as_array().cloned().unwrap_or_default();
    let mut joints: Vec<Value> = Vec::new();
    if let Some(skins) = gltf.get("skins").and_then(Value::as_array) {
        if let Some(skin) = skins.first() {
            if let Some(list) = skin["joints"].as_array() {
                joints = list
                    .iter()
                    .map(|j| {
                        let idx = j.as_u64().unwrap_or(0) as usize;
                        nodes
                            .get(idx)
                            .map(|n| n["name"].clone())
                            .unwrap_or(Value::Null)
                    })
                    .collect();
            }
        }
    }
    let mut morphs: Vec<Value> = Vec::new();
    if let Some(meshes) = gltf.get("meshes").and_then(Value::as_array) {
        for mesh in meshes {
            let names = mesh
                .get("extras")
                .and_then(|e| e.get("targetNames"))
                .and_then(Value::as_array);
            if let Some(names) = names.filter(|n| !n.is_empty()) {
                morphs = names.clone();
                break;
            }
        }
    }
    let mut animations = Vec::new();
    if let Some(anims) = gltf.get("animations").and_then(Value::as_array) {
        for anim in anims {
            let mut samplers = Vec::new();
            if let Some(list) = anim["samplers"].as_array() {
                for sampler in list {
                    let input = sampler["input"].as_u64().unwrap_or(0) as usize;
                    let times = accessor_floats(&gltf, &binchunk, input);
                    samplers.push(json!({
                        "keys": times.len(),
                        "t_min": if times.is_empty() { Value::Null } else {
                            json!(times.iter().copied().fold(f32::INFINITY, f32::min) as f64)
                        },
                        "t_max": if times.is_empty() { Value::Null } else {
                            json!(times.iter().copied().fold(f32::NEG_INFINITY, f32::max) as f64)
                        },
                        "interpolation": sampler.get("interpolation").cloned()
                            .unwrap_or_else(|| json!("LINEAR")),
                    }));
                }
            }
            animations.push(json!({
                "name": anim.get("name").cloned().unwrap_or(Value::Null),
                "channels": anim["channels"].as_array().map(|c| c.len()).unwrap_or(0),
                "samplers": samplers,
            }));
        }
    }
    Ok(json!({
        "path": path.display().to_string(),
        "joints": joints,
        "morph_targets": morphs,
        "animations": animations,
    }))
}
