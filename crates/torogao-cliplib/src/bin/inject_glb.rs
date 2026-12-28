//! Port of `tools/cliplib/inject_glb.py` (T13): freeze motion-clip/2
//! documents INTO a candidate GLB as in-GLB animations.
//!
//! Deterministic: animation data appended to the BIN chunk in a
//! fixed order (clips sorted by name, channels in document order),
//! float32 little-endian, 4-byte alignment with zero padding. Twin
//! runs are byte-identical.
//!
//! Rotation channel values in a clip are pose DELTAS (binder of
//! record: rest * delta); glTF animation values are absolute, so
//! each key is composed rest * delta here. Translation values are
//! already absolute glTF-local. With `--zero`, every rotation key
//! is replaced by the rest rotation and every translation by the
//! rest translation: the planted zero-amplitude control.

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use torogao_cliplib::pyjson::dumps_compact;

fn qmul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let (ax, ay, az, aw) = (a[0], a[1], a[2], a[3]);
    let (bx, by, bz, bw) = (b[0], b[1], b[2], b[3]);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

fn load_glb(path: &str) -> (Value, Vec<u8>) {
    let d = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    assert_eq!(&d[0..4], b"glTF");
    let ln = u32::from_le_bytes(d[12..16].try_into().unwrap()) as usize;
    let j: Value = serde_json::from_slice(&d[20..20 + ln]).unwrap();
    let off = 20 + ln;
    let bln = u32::from_le_bytes(d[off..off + 4].try_into().unwrap()) as usize;
    (j, d[off + 8..off + 8 + bln].to_vec())
}

fn add_accessor(
    j: &mut Value,
    b: &mut Vec<u8>,
    data: &[u8],
    ctype: u64,
    atype: &str,
    count: usize,
    minmax: Option<(f64, f64)>,
) -> usize {
    while b.len() % 4 != 0 {
        b.push(0);
    }
    let off = b.len();
    b.extend_from_slice(data);
    let bv = j["bufferViews"].as_array().unwrap().len();
    j["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(json!({"buffer": 0, "byteOffset": off, "byteLength": data.len()}));
    let mut acc = Map::new();
    acc.insert("bufferView".into(), json!(bv));
    acc.insert("componentType".into(), json!(ctype));
    acc.insert("type".into(), json!(atype));
    acc.insert("count".into(), json!(count));
    if let Some((mn, mx)) = minmax {
        acc.insert("min".into(), json!([mn]));
        acc.insert("max".into(), json!([mx]));
    }
    j["accessors"]
        .as_array_mut()
        .unwrap()
        .push(Value::Object(acc));
    j["accessors"].as_array().unwrap().len() - 1
}

fn f32_bytes(vals: &[f64]) -> Vec<u8> {
    vals.iter()
        .flat_map(|v| (*v as f32).to_le_bytes())
        .collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let src_path = &args[0];
    let out_path = &args[1];
    let zero = args[2..].iter().any(|p| p == "--zero");
    let clip_paths: Vec<&String> = args[2..].iter().filter(|p| *p != "--zero").collect();

    let (mut j, mut b) = load_glb(src_path);
    let nodes = j["nodes"].as_array().unwrap().clone();
    let name2idx: std::collections::HashMap<String, usize> = nodes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| {
            n.get("name")
                .and_then(|v| v.as_str())
                .map(|s| (s.to_string(), i))
        })
        .collect();

    let mut clips: Vec<Value> = clip_paths
        .iter()
        .map(|p| serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap())
        .collect();
    clips.sort_by(|a, b| a["name"].as_str().unwrap().cmp(b["name"].as_str().unwrap()));

    let mut animations = Vec::new();
    for doc in &clips {
        let rate = doc["rate"]["num"].as_f64().unwrap() / doc["rate"]["den"].as_f64().unwrap();
        let mut samplers = Vec::new();
        let mut channels = Vec::new();
        for ch in doc["channels"].as_array().unwrap() {
            let tgt = &ch["target"];
            let ni = name2idx[tgt["name"].as_str().unwrap()];
            let node = &nodes[ni];
            let keys = ch["keys"].as_array().unwrap();
            let times: Vec<f64> = keys
                .iter()
                .map(|k| (k["frame"].as_f64().unwrap() / rate) as f32 as f64)
                .collect();
            let property = tgt["property"].as_str().unwrap();
            let (arr, path) = if property == "rotation" {
                let rest: [f64; 4] = match node.get("rotation") {
                    Some(v) => [
                        v[0].as_f64().unwrap(),
                        v[1].as_f64().unwrap(),
                        v[2].as_f64().unwrap(),
                        v[3].as_f64().unwrap(),
                    ],
                    None => [0.0, 0.0, 0.0, 1.0],
                };
                let mut flat = Vec::new();
                for k in keys {
                    let v = if zero {
                        rest
                    } else {
                        let kv: [f64; 4] = [
                            k["value"][0].as_f64().unwrap(),
                            k["value"][1].as_f64().unwrap(),
                            k["value"][2].as_f64().unwrap(),
                            k["value"][3].as_f64().unwrap(),
                        ];
                        qmul(rest, kv)
                    };
                    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2] + v[3] * v[3]).sqrt();
                    flat.extend(v.iter().map(|x| x / n));
                }
                (flat, "rotation")
            } else if property == "translation" {
                let rest: Vec<f64> = match node.get("translation") {
                    Some(v) => v
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|x| x.as_f64().unwrap())
                        .collect(),
                    None => vec![0.0, 0.0, 0.0],
                };
                let mut flat = Vec::new();
                for k in keys {
                    if zero {
                        flat.extend(&rest);
                    } else {
                        flat.extend(
                            k["value"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .map(|x| x.as_f64().unwrap()),
                        );
                    }
                }
                (flat, "translation")
            } else {
                eprintln!("unsupported property {property}");
                std::process::exit(1);
            };
            let tmin = times.iter().cloned().fold(f64::INFINITY, f64::min);
            let tmax = times.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
            let tacc = add_accessor(
                &mut j,
                &mut b,
                &f32_bytes(&times),
                5126,
                "SCALAR",
                keys.len(),
                Some((tmin, tmax)),
            );
            let vacc = add_accessor(
                &mut j,
                &mut b,
                &f32_bytes(&arr),
                5126,
                if path == "rotation" { "VEC4" } else { "VEC3" },
                keys.len(),
                None,
            );
            let interp = if keys.iter().all(|k| k["interp"].as_str() == Some("step")) {
                "STEP"
            } else {
                "LINEAR"
            };
            samplers.push(json!({"input": tacc, "output": vacc, "interpolation": interp}));
            channels.push(json!({"sampler": samplers.len() - 1,
                                 "target": {"node": ni, "path": path}}));
        }
        animations.push(json!({"name": doc["name"], "samplers": samplers, "channels": channels}));
    }

    let anim_summary: Vec<String> = animations
        .iter()
        .map(|a| {
            format!(
                "('{}', {})",
                a["name"].as_str().unwrap(),
                a["channels"].as_array().unwrap().len()
            )
        })
        .collect();
    j["animations"] = Value::Array(animations);
    let blen = b.len();
    j["buffers"][0]["byteLength"] = json!(blen);
    let mut js = dumps_compact(&j).into_bytes();
    while js.len() % 4 != 0 {
        js.push(b' ');
    }
    let mut res = Vec::new();
    res.extend_from_slice(b"glTF");
    res.extend_from_slice(&2u32.to_le_bytes());
    res.extend_from_slice(&((12 + 8 + js.len() + 8 + b.len()) as u32).to_le_bytes());
    res.extend_from_slice(&(js.len() as u32).to_le_bytes());
    res.extend_from_slice(b"JSON");
    res.extend_from_slice(&js);
    res.extend_from_slice(&(b.len() as u32).to_le_bytes());
    res.extend_from_slice(b"BIN\0");
    res.extend_from_slice(&b);
    std::fs::write(out_path, &res).unwrap();
    let digest = Sha256::digest(&res);
    let hex: String = digest.iter().map(|x| format!("{x:02x}")).collect();
    println!("INJECT-OK {out_path} {hex} [{}]", anim_summary.join(", "));
}
