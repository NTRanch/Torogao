//! torogao-bench — Rust conversion of the Torogao bench's
//! pure-Python tools and the E1 bake gate.
//!
//! Converted files (KC8 class 3, Owner ruling 2026-12-28):
//! - `tools/blender/torogao_bench/clipmath.py` -> [`clipmath`]
//! - `tools/blender/torogao_bench/clipdoc.py` -> [`clipdoc`]
//! - `tools/blender/torogao_bench/census.py` -> [`census`]
//! - `tools/bake/bake_gate.py` -> [`bake_gate`]
//!
//! Behaviour is pinned by differentials against ground truth
//! captured from the Python originals before conversion
//! (`tests/differential.rs`, fixtures under `tests/gt/`), plus
//! the H2 gate's G0 check re-run on this route: `clipmath`
//! reproduces the H1 evaluator's pinned golden digests.
//!
//! The Blender-host modules that share the bench directory
//! (converter, panel, NLA front, the H2 gate/render scripts)
//! are NOT part of this conversion: they execute inside
//! Blender's embedded Python and have no Rust route there.
//!
//! Bounds: clip channels, keys, GLB accessors and census
//! collections are all read from documents whose sizes are
//! bounded by the files on disk; evaluation is linear in keys
//! per channel exactly as the Python original was.
//!
//! Load-bearing dependency note: this crate enables
//! serde_json's `float_roundtrip` feature. serde_json's default
//! float parser is not correctly rounded (measured: the golden
//! loop-hold value 0.982266286609425721 parses 1 ulp low), and
//! the Tier 2 digest is a bit-pattern hash — a 1-ulp parse
//! difference is a different digest. Python's `json` and Rust's
//! `str::parse::<f64>` are both correctly rounded.

#![forbid(unsafe_code)]

pub mod bake_gate;
pub mod census;
pub mod clipdoc;
pub mod clipmath;

/// Render a value the way Python's `json.dumps(value, indent=1,
/// sort_keys=True)` does (the bake gate's report format): keys
/// sorted at every level, one-space indent.
pub fn py_json_sorted(value: &serde_json::Value) -> String {
    fn sorted(v: &serde_json::Value) -> serde_json::Value {
        match v {
            serde_json::Value::Object(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                let mut out = serde_json::Map::new();
                for k in keys {
                    out.insert(k.clone(), sorted(&map[k]));
                }
                serde_json::Value::Object(out)
            }
            serde_json::Value::Array(items) => {
                serde_json::Value::Array(items.iter().map(sorted).collect())
            }
            other => other.clone(),
        }
    }
    let value = sorted(value);
    py_json_pretty(&value, 1)
}

/// Render a value the way Python's `json.dumps(value, indent=N)`
/// does, keeping the value's own key order (the clipdoc
/// `write_document` format at indent 2).
pub fn py_json_pretty(value: &serde_json::Value, indent: usize) -> String {
    let mut out = String::new();
    write_pretty(value, indent, &mut out);
    out
}

/// Recursive writer matching Python's `json.dumps(..., indent=N)`
/// layout: one item per line, closing bracket at the parent's
/// indent, empty containers inline as `{}` / `[]`.
fn write_pretty(value: &serde_json::Value, indent: usize, out: &mut String) {
    fn write_at(value: &serde_json::Value, indent: usize, depth: usize, out: &mut String) {
        let pad = " ".repeat(indent * (depth + 1));
        let close_pad = " ".repeat(indent * depth);
        match value {
            serde_json::Value::Object(map) if !map.is_empty() => {
                out.push('{');
                for (i, (k, v)) in map.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push('\n');
                    out.push_str(&pad);
                    out.push_str(&serde_json::to_string(k).expect("string key"));
                    out.push_str(": ");
                    write_at(v, indent, depth + 1, out);
                }
                out.push('\n');
                out.push_str(&close_pad);
                out.push('}');
            }
            serde_json::Value::Array(items) if !items.is_empty() => {
                out.push('[');
                for (i, v) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push('\n');
                    out.push_str(&pad);
                    write_at(v, indent, depth + 1, out);
                }
                out.push('\n');
                out.push_str(&close_pad);
                out.push(']');
            }
            other => {
                out.push_str(&serde_json::to_string(other).expect("scalar value"));
            }
        }
    }
    write_at(value, indent, 0, out);
}

/// Python `str()` of a parsed JSON value, for the gate detail
/// strings the Python original built with f-strings: strings
/// render as themselves, `None` as `None`, everything else as
/// its JSON text.
pub fn py_str(value: Option<&serde_json::Value>) -> String {
    match value {
        None | Some(serde_json::Value::Null) => "None".to_string(),
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

/// Python list-of-strings repr: `['a', 'b']`.
pub fn py_str_list(items: &[String]) -> String {
    let inner: Vec<String> = items
        .iter()
        .map(|s| format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'")))
        .collect();
    format!("[{}]", inner.join(", "))
}
