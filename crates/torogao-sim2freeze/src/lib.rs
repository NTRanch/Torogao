//! sim2freeze — the deterministic sim-to-freeze pipeline (Lane R3).
//!
//! Human surface:  `torogao-sim2freeze run cloth|flip --workdir DIR …`
//! (builds the test scene, bakes the sim twice, freezes both
//! runs into torogao-motion-clip/2, and reports the twin-run
//! verdict; --perturb adds the planted-control run)
//!
//! Law: sim output enters the estate ONLY as a frozen
//! motion-clip/2 document admitted by its freeze hash
//! (motion-clip-check). The consumer replay (motion-clip-eval)
//! reads the frozen document alone — it never re-simulates.
//!
//! Rust port of the former `tools/sim-to-freeze/sim2freeze.py`;
//! see `pyjson` for the byte-level compatibility rules. The
//! Blender-side scene builder/baker (`sim_scenes.py`) is a
//! bpy host script and is not part of this port.

pub mod cli;
pub mod pyjson;

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

pub const COMPILER: &str = "sim2freeze 1 (torogao-format motion_clip freeze)";
pub const BAND: &str = "tier2-1e-6";

/// (kind, name, property) channel layout per class, in the
/// Python CLASSES order.
pub fn class_channels(cls: &str) -> Option<Vec<(&'static str, &'static str, &'static str)>> {
    match cls {
        "cloth" => Some(vec![
            ("joint", "ClothMid", "rotation"),
            ("joint", "ClothTip", "rotation"),
            ("parameter", "ClothSag", "value"),
        ]),
        "flip" => Some(vec![
            ("joint", "Buoy", "translation"),
            ("joint", "Buoy", "rotation"),
        ]),
        _ => None,
    }
}

pub fn quat_mul(a: &[f64; 4], b: &[f64; 4]) -> [f64; 4] {
    let (x1, y1, z1, w1) = (a[0], a[1], a[2], a[3]);
    let (x2, y2, z2, w2) = (b[0], b[1], b[2], b[3]);
    [
        w1 * x2 + x1 * w2 + y1 * z2 - z1 * y2,
        w1 * y2 - x1 * z2 + y1 * w2 + z1 * x2,
        w1 * z2 + x1 * y2 - y1 * x2 + z1 * w2,
        w1 * w2 - x1 * x2 - y1 * y2 - z1 * z2,
    ]
}

pub fn quat_rotate(q: &[f64; 4], v: &[f64; 3]) -> [f64; 3] {
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let tx = 2.0 * (y * v[2] - z * v[1]);
    let ty = 2.0 * (z * v[0] - x * v[2]);
    let tz = 2.0 * (x * v[1] - y * v[0]);
    [
        v[0] + w * tx + (y * tz - z * ty),
        v[1] + w * ty + (z * tx - x * tz),
        v[2] + w * tz + (x * ty - y * tx),
    ]
}

fn as_f64s(v: &Value, n: usize) -> Option<Vec<f64>> {
    let arr = v.as_array()?;
    if arr.len() != n {
        return None;
    }
    arr.iter().map(|x| x.as_f64()).collect()
}

fn vec3_json(v: [f64; 3]) -> Value {
    Value::Array(v.iter().map(|x| json_f64(*x)).collect())
}

fn json_f64(f: f64) -> Value {
    serde_json::Number::from_f64(f)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

/// samples -> the clip's `surface` residual layer, or None.
///
/// The layer exists only when the sampler recorded the cloth
/// form's markers plus their rest data (the seat garment/hair
/// fixtures do; the stock flag/fluid samplers record channels
/// only and get no layer). Residuals are computed against the
/// reference chain FK the replay instruments define, so
/// consumer replay (FK + residual, from the frozen document
/// alone) reproduces the sampled marker positions to float
/// precision. The sag marker is a channel-only quantity and
/// is not carried.
pub fn build_surface(samples: &Value) -> Option<Value> {
    let frames = samples.get("frames")?.as_array()?;
    for fr in frames {
        if fr.get("markers").is_none()
            || fr.pointer("/channels/ClothMid.rotation").is_none()
            || fr.pointer("/channels/ClothTip.rotation").is_none()
        {
            return None;
        }
    }
    for k in ["rest_lengths", "markers_local", "rest_markers"] {
        samples.get(k)?;
    }
    let rl = samples.get("rest_lengths")?;
    let ml = samples.get("markers_local")?;
    let rm = samples.get("rest_markers")?;
    let top_mid = rl.get("top_mid")?.as_f64()?;
    let mid_tip = rl.get("mid_tip")?.as_f64()?;

    let mut points = Vec::new();
    let mut top = Map::new();
    top.insert("name".into(), Value::String("top".into()));
    top.insert("vertex".into(), ml.get("top")?.clone());
    top.insert("rest_position".into(), rm.get("top")?.clone());
    points.push(Value::Object(top));
    for (name, vertex_key, joint, parent, len) in [
        ("mid", "mid", "ClothMid", "top", top_mid),
        ("tip", "tip", "ClothTip", "mid", mid_tip),
    ] {
        let mut p = Map::new();
        p.insert("name".into(), Value::String(name.into()));
        p.insert("vertex".into(), ml.get(vertex_key)?.clone());
        p.insert("joint".into(), Value::String(joint.into()));
        p.insert("parent".into(), Value::String(parent.into()));
        p.insert(
            "rest_direction".into(),
            Value::Array(vec![json_f64(0.0), json_f64(0.0), json_f64(-1.0)]),
        );
        p.insert("rest_length".into(), json_f64(len));
        points.push(Value::Object(p));
    }

    let rm_top = as_f64s(rm.get("top")?, 3)?;
    let mut out_frames = Vec::new();
    for fr in frames {
        let top_p = as_f64s(fr.pointer("/markers/top")?, 3)?;
        let mid_p = as_f64s(fr.pointer("/markers/mid")?, 3)?;
        let tip_p = as_f64s(fr.pointer("/markers/tip")?, 3)?;
        let q1v = as_f64s(fr.pointer("/channels/ClothMid.rotation")?, 4)?;
        let q2v = as_f64s(fr.pointer("/channels/ClothTip.rotation")?, 4)?;
        let q1: [f64; 4] = q1v.try_into().ok()?;
        let q2: [f64; 4] = q2v.try_into().ok()?;
        let qw = quat_mul(&q1, &q2);
        let d1 = quat_rotate(&q1, &[0.0, 0.0, -top_mid]);
        let mid_fk = [top_p[0] + d1[0], top_p[1] + d1[1], top_p[2] + d1[2]];
        let d2 = quat_rotate(&qw, &[0.0, 0.0, -mid_tip]);
        let tip_fk = [mid_fk[0] + d2[0], mid_fk[1] + d2[1], mid_fk[2] + d2[2]];
        let residuals = Value::Array(vec![
            vec3_json([
                top_p[0] - rm_top[0],
                top_p[1] - rm_top[1],
                top_p[2] - rm_top[2],
            ]),
            vec3_json([
                mid_p[0] - mid_fk[0],
                mid_p[1] - mid_fk[1],
                mid_p[2] - mid_fk[2],
            ]),
            vec3_json([
                tip_p[0] - tip_fk[0],
                tip_p[1] - tip_fk[1],
                tip_p[2] - tip_fk[2],
            ]),
        ]);
        let mut f = Map::new();
        f.insert("frame".into(), fr.get("frame")?.clone());
        f.insert("residuals".into(), residuals);
        out_frames.push(Value::Object(f));
    }
    let mut surface = Map::new();
    surface.insert("points".into(), Value::Array(points));
    surface.insert("frames".into(), Value::Array(out_frames));
    Some(Value::Object(surface))
}

/// samples JSON -> torogao-motion-clip/2 source document
/// (deterministic). Writes the document to `out_path` in the
/// Python converter's byte format and returns it.
pub fn convert(
    samples_path: &std::path::Path,
    rig_path: &std::path::Path,
    cls: &str,
    out_path: &std::path::Path,
) -> std::io::Result<Value> {
    let samples: Value =
        serde_json::from_str(&std::fs::read_to_string(samples_path)?).expect("samples parse");
    let rig_hash = sha256_hex(&std::fs::read(rig_path)?);
    let frames = samples
        .get("frames")
        .and_then(Value::as_array)
        .expect("samples carry frames");
    let mut channels = Vec::new();
    for (kind, name, prop) in class_channels(cls).expect("known class") {
        let key = format!("{name}.{prop}");
        let mut keys = Vec::new();
        for (i, fr) in frames.iter().enumerate() {
            let v = fr
                .pointer(&format!("/channels/{key}"))
                .expect("channel present");
            // parameter values are scalars in /2
            let value = if kind == "parameter" {
                v.as_array()
                    .map(|a| a[0].clone())
                    .unwrap_or_else(|| v.clone())
            } else {
                v.clone()
            };
            let mut k = Map::new();
            k.insert(
                "frame".into(),
                fr.get("frame").cloned().unwrap_or(Value::Null),
            );
            k.insert(
                "interp".into(),
                Value::String(
                    if i == frames.len() - 1 {
                        "step"
                    } else {
                        "linear"
                    }
                    .into(),
                ),
            );
            k.insert("key_type".into(), Value::String("keyframe".into()));
            k.insert("value".into(), value);
            keys.push(Value::Object(k));
        }
        let mut target = Map::new();
        target.insert("kind".into(), Value::String(kind.into()));
        target.insert("name".into(), Value::String(name.into()));
        target.insert("property".into(), Value::String(prop.into()));
        let mut ch = Map::new();
        ch.insert("keys".into(), Value::Array(keys));
        ch.insert("target".into(), Value::Object(target));
        channels.push(Value::Object(ch));
    }
    let mut op = Map::new();
    op.insert("actor".into(), Value::String("converter".into()));
    op.insert(
        "op".into(),
        Value::String(format!(
            "sim bake -> clip source ({cls}); solver output enters only via freeze"
        )),
    );
    op.insert("seq".into(), Value::from(0));
    op.insert("session".into(), Value::String("sim2freeze-r3".into()));
    let mut range = Map::new();
    range.insert(
        "end".into(),
        frames
            .last()
            .and_then(|f| f.get("frame"))
            .cloned()
            .unwrap_or(Value::Null),
    );
    range.insert("start".into(), Value::from(0));
    let mut doc = Map::new();
    doc.insert("channels".into(), Value::Array(channels));
    doc.insert(
        "format".into(),
        Value::String("torogao-motion-clip/2".into()),
    );
    doc.insert("loop".into(), Value::Null);
    doc.insert("name".into(), Value::String(format!("sim2freeze-{cls}")));
    doc.insert("op_log".into(), Value::Array(vec![Value::Object(op)]));
    doc.insert("range".into(), Value::Object(range));
    doc.insert(
        "rate".into(),
        samples.get("rate").cloned().unwrap_or(Value::Null),
    );
    doc.insert("rig".into(), Value::String(rig_hash));
    let doc = Value::Object(doc);
    let mut doc = doc;
    if let Some(surface) = build_surface(&samples) {
        let obj = doc.as_object_mut().expect("doc object");
        obj.insert("surface".into(), surface);
        // the op string records the cure, exactly as the Python did
        let op_text = obj["op_log"][0]["op"].as_str().unwrap_or("").to_string();
        obj["op_log"][0]["op"] = Value::String(format!(
            "{op_text}; surface residual layer carried (cure 2026-12-07)"
        ));
    }
    std::fs::write(out_path, pyjson::dumps_sorted(&doc))?;
    Ok(doc)
}

/// max per-component delta between two samples files + first
/// differing frame.
pub fn frame_delta(a_path: &std::path::Path, b_path: &std::path::Path) -> (f64, Option<Value>) {
    let a: Value = serde_json::from_str(&std::fs::read_to_string(a_path).expect("a readable"))
        .expect("a parses");
    let b: Value = serde_json::from_str(&std::fs::read_to_string(b_path).expect("b readable"))
        .expect("b parses");
    let fa = a.get("frames").and_then(Value::as_array).expect("a frames");
    let fb = b.get("frames").and_then(Value::as_array).expect("b frames");
    let mut worst = 0.0f64;
    let mut first: Option<Value> = None;
    for (fa_i, fb_i) in fa.iter().zip(fb.iter()) {
        let chans = fa_i
            .get("channels")
            .and_then(Value::as_object)
            .expect("channels");
        for (k, va) in chans {
            let vb = fb_i
                .pointer(&format!("/channels/{k}"))
                .expect("channel in b");
            let (Some(xa), Some(xb)) = (va.as_array(), vb.as_array()) else {
                continue;
            };
            for (x, y) in xa.iter().zip(xb.iter()) {
                if let (Some(x), Some(y)) = (x.as_f64(), y.as_f64()) {
                    let d = (x - y).abs();
                    if d > 0.0 && first.is_none() {
                        first = fa_i.get("frame").cloned();
                    }
                    worst = worst.max(d);
                }
            }
        }
    }
    (worst, first)
}
