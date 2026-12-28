//! clipdoc — torogao-motion-clip/2 document handling for the
//! Torogao bench. Rust conversion of
//! `tools/blender/torogao_bench/clipdoc.py` (see that module's
//! doc comment for the discipline: rig identity, the op log,
//! channel assembly rules, and the round-trip stash rule this
//! module's equality tests serve).

use std::fmt;
use std::path::Path;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

pub const FORMAT: &str = "torogao-motion-clip/2";

pub const KEY_TYPES: [&str; 4] = ["keyframe", "breakdown", "moving_hold", "extreme"];

/// A named converter/document refusal (the Python `ClipError`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipError(pub String);

impl fmt::Display for ClipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ClipError {}

type Result<T> = std::result::Result<T, ClipError>;

/// The clip `rig` value for a hierarchy definition file:
/// lowercase hex SHA-256 of the file's bytes.
pub fn rig_identity(hierarchy_path: &Path) -> std::io::Result<String> {
    let data = std::fs::read(hierarchy_path)?;
    let mut hasher = Sha256::new();
    hasher.update(&data);
    Ok(format!("{:x}", hasher.finalize()))
}

pub fn new_document(
    name: &str,
    rig: &str,
    rate: (i64, i64),
    start: i64,
    end: i64,
    loop_: Option<(i64, i64)>,
) -> Value {
    json!({
        "format": FORMAT,
        "name": name,
        "rig": rig,
        "rate": {"num": rate.0, "den": rate.1},
        "range": {"start": start, "end": end},
        "loop": match loop_ {
            Some((s, e)) => json!({"start": s, "end": e}),
            None => Value::Null,
        },
        "channels": [],
        "shaders": [],
        "op_log": [],
    })
}

pub fn append_op(doc: &mut Value, actor: &str, session: &str, op: &str) {
    // The format caps an op at 128 bytes (TG-CLIP-FIELD-TOO-
    // LONG); anything still over is cut at a byte boundary with
    // an ellipsis marker. Python decoded the 125-byte prefix
    // with errors="ignore", which drops a trailing partial
    // UTF-8 sequence; the valid-prefix cut below is the same.
    let encoded = op.as_bytes();
    let op = if encoded.len() > 128 {
        let prefix = &encoded[..125];
        let valid = match std::str::from_utf8(prefix) {
            Ok(_) => prefix.len(),
            Err(e) => e.valid_up_to(),
        };
        format!("{}...", std::str::from_utf8(&prefix[..valid]).unwrap_or(""))
    } else {
        op.to_string()
    };
    let log = doc["op_log"].as_array_mut().expect("document op_log");
    let seq = log.len() as i64;
    log.push(json!({
        "seq": seq,
        "actor": actor,
        "session": session,
        "op": op,
    }));
}

fn frame_of(key: &Value) -> i64 {
    key["frame"].as_i64().unwrap_or(0)
}

/// Python `{!r}` of a string, for the key_type refusal message:
/// single-quoted, backslash and quote escaped.
fn py_repr_str(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// Append one channel. `keys` are objects with frame, value,
/// interp and optional in_tangent / out_tangent / key_type /
/// easing / pose_ref. Enforces the document discipline the
/// format validator checks again at freeze time, with the
/// Python original's refusal messages verbatim.
pub fn add_channel(
    doc: &mut Value,
    kind: &str,
    name: &str,
    prop: &str,
    mut keys: Vec<Value>,
) -> Result<()> {
    let target = json!({"kind": kind, "name": name, "property": prop});
    for existing in doc["channels"].as_array().expect("document channels") {
        if deep_equal(&existing["target"], &target) {
            return Err(ClipError(format!(
                "duplicate channel target {kind}:{name}:{prop}"
            )));
        }
    }
    keys.sort_by_key(frame_of);
    for pair in keys.windows(2) {
        if frame_of(&pair[1]) <= frame_of(&pair[0]) {
            return Err(ClipError(format!(
                "channel {kind}:{name}:{prop} has non-increasing key frames"
            )));
        }
    }
    let n = keys.len();
    for i in 0..n {
        let is_last = i == n - 1;
        if is_last {
            keys[i]
                .as_object_mut()
                .expect("key object")
                .insert("interp".to_string(), json!("step"));
        }
        let opens_cubic = !is_last && keys[i]["interp"].as_str() == Some("cubic");
        let prev_cubic = i > 0 && keys[i - 1]["interp"].as_str() == Some("cubic");
        if opens_cubic && keys[i].get("out_tangent").is_none() {
            return Err(ClipError(format!(
                "channel {kind}:{name}:{prop} key {} opens a cubic segment \
                 without an out_tangent",
                frame_of(&keys[i])
            )));
        }
        if !opens_cubic {
            keys[i]
                .as_object_mut()
                .expect("key object")
                .remove("out_tangent");
        }
        if prev_cubic && keys[i].get("in_tangent").is_none() {
            return Err(ClipError(format!(
                "channel {kind}:{name}:{prop} key {} closes a cubic segment \
                 without an in_tangent",
                frame_of(&keys[i])
            )));
        }
        if !prev_cubic {
            keys[i]
                .as_object_mut()
                .expect("key object")
                .remove("in_tangent");
        }
        if let Some(key_type) = keys[i].get("key_type") {
            let known = key_type
                .as_str()
                .map(|s| KEY_TYPES.contains(&s))
                .unwrap_or(false);
            if !known {
                let shown = match key_type.as_str() {
                    Some(s) => py_repr_str(s),
                    None => key_type.to_string(),
                };
                return Err(ClipError(format!(
                    "channel {kind}:{name}:{prop} key {} has unknown key_type {shown}",
                    frame_of(&keys[i])
                )));
            }
        }
    }
    doc["channels"]
        .as_array_mut()
        .expect("document channels")
        .push(json!({"target": target, "keys": keys}));
    Ok(())
}

/// Deep equality with Python's number semantics: parsed JSON
/// numbers compare by value across int/float (`1 == 1.0` in
/// Python), which the stash rule's channel test relies on.
pub fn deep_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(fx), Some(fy)) => fx == fy,
            _ => x == y,
        },
        (Value::Array(xs), Value::Array(ys)) => {
            xs.len() == ys.len() && xs.iter().zip(ys.iter()).all(|(x, y)| deep_equal(x, y))
        }
        (Value::Object(xs), Value::Object(ys)) => {
            xs.len() == ys.len()
                && xs
                    .iter()
                    .all(|(k, x)| ys.get(k).map(|y| deep_equal(x, y)).unwrap_or(false))
        }
        _ => a == b,
    }
}

/// Deep equality of two documents' channel lists (the stash
/// rule's test). Numbers compare as parsed JSON numbers.
pub fn channels_equal(a: &Value, b: &Value) -> bool {
    deep_equal(&a["channels"], &b["channels"])
}

/// Deep equality of the freeze-relevant document body
/// (everything but the freeze block, which a working document
/// never carries).
pub fn document_equal(a: &Value, b: &Value) -> bool {
    const KEYS: [&str; 8] = [
        "format", "name", "rig", "rate", "range", "loop", "channels", "shaders",
    ];
    KEYS.iter().all(|k| {
        let av = a.get(k).unwrap_or(&Value::Null);
        let bv = b.get(k).unwrap_or(&Value::Null);
        deep_equal(av, bv)
    })
}

pub fn load_document(path: &Path) -> Result<Value> {
    let text =
        std::fs::read_to_string(path).map_err(|e| ClipError(format!("{}: {e}", path.display())))?;
    let doc: Value =
        serde_json::from_str(&text).map_err(|e| ClipError(format!("{}: {e}", path.display())))?;
    if doc.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(ClipError(format!(
            "{} is not a {} document",
            path.display(),
            FORMAT
        )));
    }
    Ok(doc)
}

/// Write a working document as plain JSON (Python
/// `json.dump(..., indent=2, ensure_ascii=False)` plus a
/// trailing newline). The gate tool canonicalises at freeze
/// time; key order follows the golden documents' field order.
pub fn write_document(doc: &Value, path: &Path) -> Result<()> {
    let mut ordered = Map::new();
    for key in [
        "format", "name", "rig", "rate", "range", "loop", "channels", "shaders", "op_log",
    ] {
        let value = match key {
            "loop" => doc.get("loop").cloned().unwrap_or(Value::Null),
            "shaders" => doc.get("shaders").cloned().unwrap_or_else(|| json!([])),
            _ => doc.get(key).cloned().unwrap_or(Value::Null),
        };
        ordered.insert(key.to_string(), value);
    }
    if let Some(freeze) = doc.get("freeze") {
        ordered.insert("freeze".to_string(), freeze.clone());
    }
    let text = crate::py_json_pretty(&Value::Object(ordered), 2);
    std::fs::write(path, format!("{text}\n"))
        .map_err(|e| ClipError(format!("{}: {e}", path.display())))?;
    Ok(())
}
