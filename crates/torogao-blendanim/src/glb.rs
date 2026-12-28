//! GLB reading for the bench: the rig binding (rest data
//! from the rig's GLB of record) and the A10.2-shape census.
//! Native ports of `converter.RigBinding` and `census.py`.

use serde_json::Value;
use std::collections::HashMap;

use crate::{Refusal, Result};

pub struct Glb {
    pub json: Value,
    pub bin: Vec<u8>,
}

pub fn load_glb(path: &std::path::Path) -> Result<Glb> {
    let data =
        std::fs::read(path).map_err(|e| Refusal(format!("cannot read {}: {e}", path.display())))?;
    if data.len() < 20 || &data[0..4] != b"glTF" {
        return Err(Refusal(format!("{} is not a GLB", path.display())));
    }
    let json_len = u32::from_le_bytes(data[12..16].try_into().unwrap()) as usize;
    let json: Value = serde_json::from_slice(&data[20..20 + json_len])
        .map_err(|e| Refusal(format!("cannot parse GLB JSON in {}: {e}", path.display())))?;
    let off = 20 + json_len;
    let mut bin = Vec::new();
    if off + 8 <= data.len() {
        let bin_len = u32::from_le_bytes(data[off..off + 4].try_into().unwrap()) as usize;
        let end = (off + 8 + bin_len).min(data.len());
        bin = data[off + 8..end].to_vec();
    }
    Ok(Glb { json, bin })
}

fn node_name(json: &Value, index: usize) -> String {
    json["nodes"][index]["name"]
        .as_str()
        .unwrap_or("")
        .to_string()
}

/// Rest-state facts about one rig, from its GLB: the joint
/// set, the root joint, rest node translations, morph names.
pub struct RigBinding {
    pub joint_names: Vec<String>,
    pub root_joint: String,
    pub rest_translation: HashMap<String, [f64; 3]>,
    pub morph_names: Vec<String>,
}

impl RigBinding {
    pub fn from_glb(glb: &Glb) -> Result<RigBinding> {
        let json = &glb.json;
        let nodes = json["nodes"]
            .as_array()
            .ok_or_else(|| Refusal("GLB has no nodes".to_string()))?;
        let skin = &json["skins"][0];
        let joints: Vec<usize> = skin["joints"]
            .as_array()
            .ok_or_else(|| Refusal("GLB skin has no joints".to_string()))?
            .iter()
            .filter_map(Value::as_u64)
            .map(|j| j as usize)
            .collect();
        let joint_names: Vec<String> = joints.iter().map(|&j| node_name(json, j)).collect();
        let mut child_of: HashMap<usize, usize> = HashMap::new();
        for (i, node) in nodes.iter().enumerate() {
            if let Some(children) = node.get("children").and_then(Value::as_array) {
                for child in children {
                    if let Some(c) = child.as_u64() {
                        child_of.insert(c as usize, i);
                    }
                }
            }
        }
        let joint_set: std::collections::HashSet<usize> = joints.iter().cloned().collect();
        let mut root_joint = String::new();
        let mut rest_translation = HashMap::new();
        for &j in &joints {
            let node = &nodes[j];
            let name = node_name(json, j);
            let translation = node
                .get("translation")
                .and_then(Value::as_array)
                .map(|a| {
                    [
                        a.first().and_then(Value::as_f64).unwrap_or(0.0),
                        a.get(1).and_then(Value::as_f64).unwrap_or(0.0),
                        a.get(2).and_then(Value::as_f64).unwrap_or(0.0),
                    ]
                })
                .unwrap_or([0.0, 0.0, 0.0]);
            rest_translation.insert(name.clone(), translation);
            let parent_is_joint = child_of
                .get(&j)
                .map(|p| joint_set.contains(p))
                .unwrap_or(false);
            if !parent_is_joint {
                root_joint = name;
            }
        }
        Ok(RigBinding {
            joint_names,
            root_joint,
            rest_translation,
            morph_names: morph_names(json),
        })
    }
}

/// The first mesh's `extras.targetNames`, in file order.
pub fn morph_names(json: &Value) -> Vec<String> {
    if let Some(meshes) = json.get("meshes").and_then(Value::as_array) {
        for mesh in meshes {
            if let Some(names) = mesh
                .get("extras")
                .and_then(|e| e.get("targetNames"))
                .and_then(Value::as_array)
            {
                if !names.is_empty() {
                    return names
                        .iter()
                        .filter_map(|n| n.as_str().map(str::to_string))
                        .collect();
                }
            }
        }
    }
    Vec::new()
}

fn accessor_floats(glb: &Glb, index: usize) -> Result<Vec<f32>> {
    let acc = &glb.json["accessors"][index];
    if acc["componentType"].as_u64() != Some(5126) || acc["type"].as_str() != Some("SCALAR") {
        return Err(Refusal(format!(
            "accessor {index} is not a SCALAR float accessor"
        )));
    }
    let view = &glb.json["bufferViews"][acc["bufferView"].as_u64().unwrap_or(0) as usize];
    let start = view.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize
        + acc.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let count = acc["count"].as_u64().unwrap_or(0) as usize;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = start + 4 * i;
        let bytes: [u8; 4] = glb
            .bin
            .get(off..off + 4)
            .ok_or_else(|| Refusal("GLB bin chunk too short for accessor".to_string()))?
            .try_into()
            .unwrap();
        out.push(f32::from_le_bytes(bytes));
    }
    Ok(out)
}

/// The census document, in census.py's shape.
pub fn census_glb(glb: &Glb, path: &str) -> Result<Value> {
    let json = &glb.json;
    let mut joints = Vec::new();
    if let Some(skins) = json.get("skins").and_then(Value::as_array) {
        if let Some(first) = skins.first() {
            if let Some(js) = first.get("joints").and_then(Value::as_array) {
                for j in js {
                    joints.push(Value::String(node_name(
                        json,
                        j.as_u64().unwrap_or(0) as usize,
                    )));
                }
            }
        }
    }
    let mut animations = Vec::new();
    if let Some(anims) = json.get("animations").and_then(Value::as_array) {
        for anim in anims {
            let mut samplers = Vec::new();
            if let Some(ss) = anim.get("samplers").and_then(Value::as_array) {
                for sampler in ss {
                    let input = sampler["input"].as_u64().unwrap_or(0) as usize;
                    let times = accessor_floats(glb, input)?;
                    let (t_min, t_max) = if times.is_empty() {
                        (Value::Null, Value::Null)
                    } else {
                        (
                            serde_json::json!(times.iter().cloned().fold(f32::INFINITY, f32::min)),
                            serde_json::json!(
                                times.iter().cloned().fold(f32::NEG_INFINITY, f32::max)
                            ),
                        )
                    };
                    samplers.push(serde_json::json!({
                        "keys": times.len(),
                        "t_min": t_min,
                        "t_max": t_max,
                        "interpolation": sampler.get("interpolation")
                            .and_then(Value::as_str).unwrap_or("LINEAR"),
                    }));
                }
            }
            animations.push(serde_json::json!({
                "name": anim.get("name").cloned().unwrap_or(Value::Null),
                "channels": anim.get("channels").and_then(Value::as_array)
                    .map(|c| c.len()).unwrap_or(0),
                "samplers": samplers,
            }));
        }
    }
    Ok(serde_json::json!({
        "path": path,
        "joints": joints,
        "morph_targets": morph_names(json),
        "animations": animations,
    }))
}
