//! Deterministic GLB export: skinned mesh + skeleton + clips.
//!
//! The binary is assembled by hand (JSON chunk + one BIN chunk)
//! with a fixed accessor layout and fixed key order, so two runs
//! over the same input produce byte-identical output — the
//! determinism gate compares SHA-256 of twin runs. No timestamps,
//! no hash-map iteration, no platform-dependent formatting: floats
//! go out as raw little-endian f32 bits.

use crate::clips::Clip;
use crate::math::Mat4;
use crate::mesh::Mesh;
use crate::skeleton::{BONE_NAMES, Skeleton, parents};
use crate::weights::SkinWeights;
use serde_json::{Value, json};

struct BufferBuilder {
    data: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl BufferBuilder {
    fn new() -> Self {
        BufferBuilder {
            data: Vec::new(),
            views: Vec::new(),
            accessors: Vec::new(),
        }
    }
    fn pad4(&mut self) {
        while self.data.len() % 4 != 0 {
            self.data.push(0);
        }
    }
    /// Append a typed array; returns the accessor index.
    fn push(
        &mut self,
        bytes: &[u8],
        component: u32,
        ty: &str,
        count: usize,
        minmax: Option<(Vec<f64>, Vec<f64>)>,
    ) -> usize {
        self.pad4();
        let offset = self.data.len();
        self.data.extend_from_slice(bytes);
        self.views.push(json!({
            "buffer": 0, "byteOffset": offset, "byteLength": bytes.len()
        }));
        let view = self.views.len() - 1;
        let mut acc = json!({
            "bufferView": view, "componentType": component, "count": count, "type": ty
        });
        if let Some((min, max)) = minmax {
            acc["min"] = json!(min);
            acc["max"] = json!(max);
        }
        self.accessors.push(acc);
        self.accessors.len() - 1
    }
}

fn f32_bytes(v: &[f32]) -> Vec<u8> {
    let mut b = Vec::with_capacity(v.len() * 4);
    for x in v {
        b.extend_from_slice(&x.to_le_bytes());
    }
    b
}

pub fn export_glb(
    mesh: &Mesh,
    skel: &Skeleton,
    skin: &SkinWeights,
    clips: &[Clip],
) -> Result<Vec<u8>, crate::AutoRigError> {
    let normals = mesh.compute_normals();
    let mut bb = BufferBuilder::new();

    // POSITION
    let mut pos_flat = Vec::with_capacity(mesh.positions.len() * 3);
    let (lo, hi) = mesh.bounds();
    for p in &mesh.positions {
        pos_flat.extend_from_slice(p);
    }
    let acc_pos = bb.push(
        &f32_bytes(&pos_flat),
        5126,
        "VEC3",
        mesh.positions.len(),
        Some((
            vec![lo[0] as f64, lo[1] as f64, lo[2] as f64],
            vec![hi[0] as f64, hi[1] as f64, hi[2] as f64],
        )),
    );
    // NORMAL
    let mut nrm_flat = Vec::with_capacity(normals.len() * 3);
    for n in &normals {
        nrm_flat.extend_from_slice(n);
    }
    let acc_nrm = bb.push(&f32_bytes(&nrm_flat), 5126, "VEC3", normals.len(), None);
    // JOINTS_0 (u8 vec4)
    let mut jbytes = Vec::with_capacity(skin.joints.len() * 4);
    for j in &skin.joints {
        jbytes.extend(j.iter().map(|&v| v as u8));
    }
    let acc_joints = bb.push(&jbytes, 5121, "VEC4", skin.joints.len(), None);
    // WEIGHTS_0
    let mut w_flat = Vec::with_capacity(skin.weights.len() * 4);
    for w in &skin.weights {
        w_flat.extend_from_slice(w);
    }
    let acc_weights = bb.push(&f32_bytes(&w_flat), 5126, "VEC4", skin.weights.len(), None);
    // Indices (u32)
    let mut ibytes = Vec::with_capacity(mesh.indices.len() * 4);
    for i in &mesh.indices {
        ibytes.extend_from_slice(&i.to_le_bytes());
    }
    let acc_idx = bb.push(&ibytes, 5125, "SCALAR", mesh.indices.len(), None);
    // Inverse bind matrices: translation(-joint) per bone.
    let mut ibm = Vec::with_capacity(22 * 16);
    for j in &skel.joints {
        ibm.extend_from_slice(&Mat4::translation([-j[0], -j[1], -j[2]]).0);
    }
    let acc_ibm = bb.push(&f32_bytes(&ibm), 5126, "MAT4", 22, None);

    // Animations: per clip, per animated bone, time + rotation
    // (+ Hips translation). A bone is animated if any frame's
    // rotation differs from identity by > 1e-7.
    let mut animations: Vec<Value> = Vec::new();
    let par = parents();
    for clip in clips {
        let steps = clip.frames.len() - 1;
        let mut times = Vec::with_capacity(clip.frames.len());
        for i in 0..=steps {
            times.push(i as f32 / clip.fps);
        }
        let acc_time = bb.push(
            &f32_bytes(&times),
            5126,
            "SCALAR",
            times.len(),
            Some((vec![0.0], vec![clip.duration_s as f64])),
        );
        let mut channels: Vec<Value> = Vec::new();
        let mut samplers: Vec<Value> = Vec::new();
        for b in 1..22 {
            let animated = clip.frames.iter().any(|f| {
                (f.rotations[b].x).abs() > 1e-7
                    || (f.rotations[b].y).abs() > 1e-7
                    || (f.rotations[b].z).abs() > 1e-7
                    || (f.rotations[b].w - 1.0).abs() > 1e-7
            });
            if !animated {
                continue;
            }
            let mut rot = Vec::with_capacity(clip.frames.len() * 4);
            for f in &clip.frames {
                let q = f.rotations[b];
                rot.extend_from_slice(&[q.x, q.y, q.z, q.w]);
            }
            let acc_rot = bb.push(&f32_bytes(&rot), 5126, "VEC4", clip.frames.len(), None);
            samplers.push(json!({"input": acc_time, "interpolation": "LINEAR", "output": acc_rot}));
            channels.push(json!({
                "sampler": samplers.len() - 1,
                "target": {"node": b, "path": "rotation"}
            }));
        }
        // Hips translation (bob), node = Hips; base translation is
        // the node's own, keys are absolute node translations.
        let hips_base = {
            let p = par[crate::skeleton::HIPS].unwrap();
            crate::math::sub(skel.joints[crate::skeleton::HIPS], skel.joints[p])
        };
        let mut tr = Vec::with_capacity(clip.frames.len() * 3);
        for f in &clip.frames {
            tr.extend_from_slice(&[
                hips_base[0] + f.hips_offset[0],
                hips_base[1] + f.hips_offset[1],
                hips_base[2] + f.hips_offset[2],
            ]);
        }
        let acc_tr = bb.push(&f32_bytes(&tr), 5126, "VEC3", clip.frames.len(), None);
        samplers.push(json!({"input": acc_time, "interpolation": "LINEAR", "output": acc_tr}));
        channels.push(json!({
            "sampler": samplers.len() - 1,
            "target": {"node": crate::skeleton::HIPS, "path": "translation"}
        }));
        animations.push(json!({"name": clip.name, "channels": channels, "samplers": samplers}));
    }

    // Nodes: 0..21 bones (node index == bone index), 22 = mesh.
    let mut nodes: Vec<Value> = Vec::new();
    for b in 0..22 {
        let t = match par[b] {
            None => skel.joints[b],
            Some(p) => crate::math::sub(skel.joints[b], skel.joints[p]),
        };
        let mut children: Vec<usize> = (0..22).filter(|&c| par[c] == Some(b)).collect();
        children.sort_unstable();
        let mut node = json!({"name": BONE_NAMES[b], "translation": [t[0], t[1], t[2]]});
        if !children.is_empty() {
            node["children"] = json!(children);
        }
        nodes.push(node);
    }
    nodes.push(json!({
        "name": "Mesh",
        "mesh": 0,
        "skin": 0
    }));

    let doc = json!({
        "asset": {"version": "2.0", "generator": "torogao-autorig"},
        "scene": 0,
        "scenes": [{"nodes": [0, 22]}],
        "nodes": nodes,
        "meshes": [{"primitives": [{
            "attributes": {"POSITION": acc_pos, "NORMAL": acc_nrm, "JOINTS_0": acc_joints, "WEIGHTS_0": acc_weights},
            "indices": acc_idx,
            "mode": 4
        }]}],
        "skins": [{
            "inverseBindMatrices": acc_ibm,
            "joints": (0..22).collect::<Vec<usize>>(),
            "skeleton": 0
        }],
        "animations": animations,
        "buffers": [{"byteLength": bb.data.len()}],
        "bufferViews": bb.views,
        "accessors": bb.accessors
    });

    let json_bytes = serde_json::to_vec(&doc)
        .map_err(|e| crate::AutoRigError::Parse(format!("GLB JSON: {e}")))?;
    let json_padded = json_bytes.len().div_ceil(4) * 4;
    let bin_padded = bb.data.len().div_ceil(4) * 4;
    let total = 12 + 8 + json_padded + 8 + bin_padded;
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_padded as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    while out.len() < 12 + 8 + json_padded {
        out.push(b' ');
    }
    out.extend_from_slice(&(bin_padded as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bb.data);
    while out.len() < total {
        out.push(0);
    }
    Ok(out)
}
