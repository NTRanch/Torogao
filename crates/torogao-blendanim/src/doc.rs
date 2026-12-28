//! `torogao-motion-clip/2` document handling — the native
//! port of the bench's `clipdoc.py`.
//!
//! The bench authors *working* documents. Canonicalisation
//! and freezing belong to the estate gate tool
//! (`motion-clip-check`, torogao-format): the bench never
//! writes a freeze block, and a document is only ever called
//! frozen after that tool has stamped it. What lives here is
//! the document discipline the converter needs: the op log,
//! channel assembly with its tangent discipline, and the
//! equality tests the round-trip stash rule uses.

use serde_json::{Map, Value};

use crate::{Refusal, Result};

pub const FORMAT: &str = "torogao-motion-clip/2";

pub const KEY_TYPES: [&str; 4] = ["keyframe", "breakdown", "moving_hold", "extreme"];

/// The clip `rig` value for a hierarchy definition file:
/// lowercase hex SHA-256 of the file's bytes.
pub fn rig_identity(path: &std::path::Path) -> Result<String> {
    let bytes =
        std::fs::read(path).map_err(|e| Refusal(format!("cannot read {}: {e}", path.display())))?;
    use sha2::Digest;
    Ok(format!("{:x}", sha2::Sha256::digest(&bytes)))
}

pub fn new_document(
    name: &str,
    rig: &str,
    rate: (i64, i64),
    start: i64,
    end: i64,
    loop_range: Option<(i64, i64)>,
) -> Value {
    let loop_value = match loop_range {
        Some((s, e)) => serde_json::json!({"start": s, "end": e}),
        None => Value::Null,
    };
    serde_json::json!({
        "format": FORMAT,
        "name": name,
        "rig": rig,
        "rate": {"num": rate.0, "den": rate.1},
        "range": {"start": start, "end": end},
        "loop": loop_value,
        "channels": [],
        "shaders": [],
        "op_log": [],
    })
}

/// Append one op-log entry. The format caps an op at 128
/// bytes; anything over is cut at a byte boundary with an
/// ellipsis marker so the document always validates (the
/// Python discipline, byte for byte).
pub fn append_op(doc: &mut Value, actor: &str, session: &str, op: &str) {
    let mut op = op.to_string();
    if op.len() > 128 {
        let bytes = op.as_bytes();
        let cut = String::from_utf8_lossy(&bytes[..125]).into_owned();
        op = format!("{cut}...");
    }
    let log = doc
        .get_mut("op_log")
        .and_then(Value::as_array_mut)
        .expect("document carries an op_log array");
    let seq = log.len() as i64;
    log.push(serde_json::json!({
        "seq": seq, "actor": actor, "session": session, "op": op,
    }));
}

/// Append one channel, enforcing the document discipline the
/// format validator checks again at freeze time: duplicate
/// targets refused, keys sorted by frame, the final key's
/// interp forced to `step`, tangents present exactly where
/// the segment structure obliges them.
pub fn add_channel(
    doc: &mut Value,
    kind: &str,
    name: &str,
    prop: &str,
    mut keys: Vec<Value>,
) -> Result<()> {
    let target = serde_json::json!({
        "kind": kind, "name": name, "property": prop,
    });
    let channels = doc
        .get_mut("channels")
        .and_then(Value::as_array_mut)
        .expect("document carries a channels array");
    for existing in channels.iter() {
        if existing.get("target") == Some(&target) {
            return Err(Refusal(format!(
                "duplicate channel target {kind}:{name}:{prop}"
            )));
        }
    }
    keys.sort_by_key(|k| k.get("frame").and_then(Value::as_i64).unwrap_or(0));
    for pair in keys.windows(2) {
        let prev = pair[0].get("frame").and_then(Value::as_i64).unwrap_or(0);
        let cur = pair[1].get("frame").and_then(Value::as_i64).unwrap_or(0);
        if cur <= prev {
            return Err(Refusal(format!(
                "channel {kind}:{name}:{prop} has non-increasing key frames"
            )));
        }
    }
    let n = keys.len();
    for i in 0..n {
        let is_last = i == n - 1;
        if is_last {
            keys[i]["interp"] = Value::String("step".to_string());
        }
        let interp = keys[i]
            .get("interp")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let opens_cubic = !is_last && interp == "cubic";
        let prev_cubic =
            i > 0 && keys[i - 1].get("interp").and_then(Value::as_str) == Some("cubic");
        let frame = keys[i].get("frame").and_then(Value::as_i64).unwrap_or(0);
        if opens_cubic && keys[i].get("out_tangent").is_none() {
            return Err(Refusal(format!(
                "channel {kind}:{name}:{prop} key {frame} opens a cubic \
                 segment without an out_tangent"
            )));
        }
        if !opens_cubic {
            if let Some(obj) = keys[i].as_object_mut() {
                obj.remove("out_tangent");
            }
        }
        if prev_cubic && keys[i].get("in_tangent").is_none() {
            return Err(Refusal(format!(
                "channel {kind}:{name}:{prop} key {frame} closes a cubic \
                 segment without an in_tangent"
            )));
        }
        if !prev_cubic {
            if let Some(obj) = keys[i].as_object_mut() {
                obj.remove("in_tangent");
            }
        }
        if let Some(key_type) = keys[i].get("key_type").and_then(Value::as_str) {
            if !KEY_TYPES.contains(&key_type) {
                return Err(Refusal(format!(
                    "channel {kind}:{name}:{prop} key {frame} has unknown \
                     key_type {key_type:?}"
                )));
            }
        }
    }
    channels.push(serde_json::json!({"target": target, "keys": keys}));
    Ok(())
}

/// Deep equality with JSON-number comparison by value (the
/// Python `==` the stash rule's tests use: 1 == 1.0 there).
pub fn json_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(u, v)| json_equal(u, v))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).map(|w| json_equal(v, w)).unwrap_or(false))
        }
        _ => a == b,
    }
}

/// Deep equality of two documents' channel lists (the stash
/// rule's test).
pub fn channels_equal(a: &Value, b: &Value) -> bool {
    match (a.get("channels"), b.get("channels")) {
        (Some(x), Some(y)) => json_equal(x, y),
        _ => false,
    }
}

/// Deep equality of the freeze-relevant document body
/// (everything but the freeze block).
pub fn document_equal(a: &Value, b: &Value) -> bool {
    const KEYS: [&str; 8] = [
        "format", "name", "rig", "rate", "range", "loop", "channels", "shaders",
    ];
    KEYS.iter().all(|k| {
        json_equal(
            a.get(k).unwrap_or(&Value::Null),
            b.get(k).unwrap_or(&Value::Null),
        )
    })
}

pub fn load_document(path: &std::path::Path) -> Result<Value> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| Refusal(format!("cannot read {}: {e}", path.display())))?;
    let doc: Value = serde_json::from_str(&text)
        .map_err(|e| Refusal(format!("cannot parse {}: {e}", path.display())))?;
    if doc.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(Refusal(format!(
            "{} is not a {FORMAT} document",
            path.display()
        )));
    }
    Ok(doc)
}

/// Write a working document as plain JSON, fields in the
/// golden documents' order. The gate tool canonicalises at
/// freeze time.
pub fn write_document(doc: &Value, path: &std::path::Path) -> Result<()> {
    let mut ordered = Map::new();
    for key in [
        "format", "name", "rig", "rate", "range", "loop", "channels", "shaders", "op_log", "freeze",
    ] {
        match (key, doc.get(key)) {
            ("loop", _) => {
                ordered.insert(
                    "loop".to_string(),
                    doc.get("loop").cloned().unwrap_or(Value::Null),
                );
            }
            ("shaders", _) => {
                ordered.insert(
                    "shaders".to_string(),
                    doc.get("shaders").cloned().unwrap_or(Value::Array(vec![])),
                );
            }
            ("freeze", None) => {}
            (_, Some(value)) => {
                ordered.insert(key.to_string(), value.clone());
            }
            _ => {}
        }
    }
    let text = serde_json::to_string_pretty(&Value::Object(ordered))
        .map_err(|e| Refusal(format!("cannot serialise document: {e}")))?;
    std::fs::write(path, format!("{text}\n"))
        .map_err(|e| Refusal(format!("cannot write {}: {e}", path.display())))?;
    Ok(())
}
