//! Rebuild a canonical rig document from a canonical-base GLB.
//! Port of the Python `retarget/build_canonical162.py`: the rest pose
//! comes from the skin's inverse bind matrices (world = inv(IBM)),
//! NOT from node world transforms — in the canonical GLB the two
//! disagree by up to ~1.9 cm and the IBMs encode the true bind pose.
//!
//! One named difference from the Python: scipy's
//! `Rotation.from_matrix(...).as_quat()` does not canonicalise the
//! quaternion sign; this port emits the canonical sign (w >= 0) via
//! `pose_math::quat_from_matrix`. q and -q are the same rotation; the
//! differential compares rotations up to sign.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::pose_math as pm;
use crate::{Result, invalid};

fn accessor_f32(gltf: &Value, bin: &[u8], idx: usize) -> Result<Vec<f32>> {
    let a = &gltf["accessors"][idx];
    let bv = &gltf["bufferViews"][a["bufferView"].as_u64().unwrap_or(0) as usize];
    let off = bv["byteOffset"].as_u64().unwrap_or(0) as usize
        + a["byteOffset"].as_u64().unwrap_or(0) as usize;
    let cols = match a["type"].as_str().unwrap_or("") {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT4" => 16,
        _ => return invalid("unsupported accessor type"),
    };
    let count = a["count"].as_u64().unwrap_or(0) as usize;
    let ct = a["componentType"].as_u64().unwrap_or(0);
    if ct != 5126 {
        return invalid("build-rig expects float32 accessors for IBM data");
    }
    let total = count
        .checked_mul(cols)
        .filter(|t| *t <= 1_000_000)
        .ok_or_else(|| crate::MocapError::Invalid("accessor size out of bounds".to_string()))?;
    let mut out = Vec::with_capacity(total);
    for i in 0..total {
        let o = off + i * 4;
        let bytes: [u8; 4] = bin
            .get(o..o + 4)
            .and_then(|s| s.try_into().ok())
            .ok_or_else(|| crate::MocapError::Invalid("accessor overruns BIN chunk".to_string()))?;
        out.push(f32::from_le_bytes(bytes));
    }
    Ok(out)
}

fn load_glb(data: &[u8]) -> Result<(Value, Vec<u8>)> {
    if data.len() < 20 || &data[0..4] != b"glTF" {
        return invalid("not a GLB file");
    }
    let clen = u32::from_le_bytes(data[12..16].try_into().unwrap()) as usize;
    let gltf: Value = serde_json::from_slice(&data[20..20 + clen])
        .map_err(|e| crate::MocapError::Invalid(format!("GLB JSON chunk: {e}")))?;
    let off = 20 + clen;
    if data.len() < off + 8 {
        return invalid("GLB missing BIN chunk");
    }
    let blen = u32::from_le_bytes(data[off..off + 4].try_into().unwrap()) as usize;
    let bin = data
        .get(off + 8..off + 8 + blen)
        .ok_or_else(|| crate::MocapError::Invalid("GLB BIN chunk truncated".to_string()))?
        .to_vec();
    Ok((gltf, bin))
}

fn invert4(m: [[f64; 4]; 4]) -> Result<[[f64; 4]; 4]> {
    // Gauss-Jordan with partial pivoting on [m | I].
    let mut a = [[0.0; 8]; 4];
    for r in 0..4 {
        for c in 0..4 {
            a[r][c] = m[r][c];
        }
        a[r][4 + r] = 1.0;
    }
    for col in 0..4 {
        let mut piv = col;
        for r in col + 1..4 {
            if a[r][col].abs() > a[piv][col].abs() {
                piv = r;
            }
        }
        if a[piv][col].abs() < 1e-300 {
            return invalid("singular inverse bind matrix");
        }
        a.swap(col, piv);
        let d = a[col][col];
        for cell in a[col].iter_mut() {
            *cell /= d;
        }
        for r in 0..4 {
            if r != col && a[r][col] != 0.0 {
                let factor = a[r][col];
                for c in 0..8 {
                    let v = factor * a[col][c];
                    a[r][c] -= v;
                }
            }
        }
    }
    let mut out = [[0.0; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            out[r][c] = a[r][4 + c];
        }
    }
    Ok(out)
}

/// Build the rig document from GLB bytes. `source_glb` is recorded
/// verbatim in the document, as the Python did.
pub fn build_rig_document(data: &[u8], source_glb: &str) -> Result<Value> {
    let (gltf, bin) = load_glb(data)?;
    let skin = &gltf["skins"][0];
    let joints: Vec<usize> = skin["joints"]
        .as_array()
        .ok_or_else(|| crate::MocapError::Invalid("skin.joints missing".to_string()))?
        .iter()
        .map(|j| j.as_u64().unwrap_or(0) as usize)
        .collect();
    let nodes = gltf["nodes"]
        .as_array()
        .ok_or_else(|| crate::MocapError::Invalid("gltf.nodes missing".to_string()))?;
    let name_of = |ni: usize| -> Option<String> {
        nodes
            .get(ni)
            .and_then(|n| n.get("name"))
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let mut parent_of: std::collections::BTreeMap<usize, usize> = Default::default();
    for (ni, node) in nodes.iter().enumerate() {
        if let Some(children) = node.get("children").and_then(Value::as_array) {
            for c in children {
                if let Some(ci) = c.as_u64() {
                    parent_of.insert(ci as usize, ni);
                }
            }
        }
    }
    let jointset: std::collections::BTreeSet<usize> = joints.iter().copied().collect();
    let mut hierarchy: Vec<Value> = Vec::new();
    for &j in &joints {
        let mut p = parent_of.get(&j).copied();
        while let Some(pi) = p {
            if jointset.contains(&pi) {
                break;
            }
            p = parent_of.get(&pi).copied();
        }
        hierarchy.push(json!({
            "name": name_of(j),
            "parent": p.and_then(name_of),
        }));
    }
    let ibm_idx = skin["inverseBindMatrices"].as_u64().unwrap_or(0) as usize;
    let flat = accessor_f32(&gltf, &bin, ibm_idx)?;
    if flat.len() < joints.len() * 16 {
        return invalid("IBM accessor shorter than the joint list");
    }
    let mut rest = serde_json::Map::new();
    for (i, &j) in joints.iter().enumerate() {
        // GLB stores matrices column-major; numpy reshaped then
        // transposed, i.e. world[row][col] = flat[col*4+row].
        let mut ibm = [[0.0; 4]; 4];
        for r in 0..4 {
            for c in 0..4 {
                ibm[r][c] = flat[i * 16 + c * 4 + r] as f64;
            }
        }
        let world = invert4(ibm)?;
        let rot = [
            [world[0][0], world[0][1], world[0][2]],
            [world[1][0], world[1][1], world[1][2]],
            [world[2][0], world[2][1], world[2][2]],
        ];
        let q = pm::quat_from_matrix(rot);
        let name = name_of(j).unwrap_or_default();
        rest.insert(
            name,
            json!({
                "pos": [world[0][3], world[1][3], world[2][3]],
                "quat_xyzw": [q[0], q[1], q[2], q[3]],
            }),
        );
    }
    // Hierarchy identity hash over the canonical JSON of the hierarchy
    // alone (sorted keys, compact separators — as the Python computed).
    let canon = serde_json::to_string(&Value::Array(hierarchy.clone()))
        .map_err(|e| crate::MocapError::Invalid(format!("hierarchy serialise: {e}")))?;
    let mut hasher = Sha256::new();
    hasher.update(canon.as_bytes());
    let sha = format!("{:x}", hasher.finalize());
    Ok(json!({
        "hierarchy": hierarchy,
        "rest": Value::Object(rest),
        "hierarchy_sha256": sha,
        "source_glb": source_glb,
        "rest_source": "inverse bind matrices (world = inv(IBM))",
    }))
}
