//! The graph document: a ComfyUI-shaped node graph
//! (API format — a JSON object mapping node ids to
//! `{class_type, inputs}` objects, where an input is a
//! literal or a `[node_id, slot]` link), its identity
//! canonicalisation, and the structural lint the
//! executor runs before anything executes.
//!
//! Graph identity is the estate's
//! `json-sort-keys-compact-utf8-v1` canonicalisation
//! (the workflows registry's scheme): object keys sorted
//! recursively, compact separators, UTF-8 — the SHA-256
//! of that byte string is the graph's identity, the same
//! identity `workflows/comfy/REGISTRY.toml` records.

use std::collections::BTreeMap;

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::error::{GraphError, Result, lint};

/// Maximum graph document size in bytes (16 MiB): the
/// registered graphs are kilobytes; the bound exists so
/// a hostile or corrupt document is refused before it is
/// parsed into memory structures.
pub const MAX_GRAPH_BYTES: usize = 16 * 1024 * 1024;

/// Maximum node count in one graph.
pub const MAX_NODES: usize = 4096;

/// One node of the graph.
#[derive(Debug, Clone)]
pub struct Node {
    /// The node's class (`class_type` in the document).
    pub class_type: String,
    /// The node's inputs: literals and links, by name.
    pub inputs: Map<String, Value>,
}

/// A parsed graph document.
#[derive(Debug, Clone)]
pub struct Graph {
    /// Nodes by id, in document (sorted-key) order.
    pub nodes: BTreeMap<String, Node>,
    /// The document's SHA-256 under the identity
    /// canonicalisation.
    pub sha256: String,
}

impl Graph {
    /// Parse a graph document (JSON text, API format).
    ///
    /// # Errors
    /// Returns `graph parse` on invalid JSON or a shape
    /// that is not an object of node objects, and
    /// `graph lint` when the document exceeds
    /// [`MAX_GRAPH_BYTES`] or [`MAX_NODES`].
    pub fn parse(text: &str) -> Result<Graph> {
        if text.len() > MAX_GRAPH_BYTES {
            return Err(lint(
                "",
                format!(
                    "graph document is {} bytes, over the {MAX_GRAPH_BYTES}-byte bound",
                    text.len()
                ),
            ));
        }
        let value: Value = serde_json::from_str(text).map_err(|e| GraphError::Parse {
            what: "graph document".into(),
            detail: e.to_string(),
        })?;
        Self::from_value(&value)
    }

    /// Build a graph from an already-parsed JSON value
    /// (the CLI's `--set` overrides mutate the value
    /// before this runs).
    ///
    /// # Errors
    /// Returns `graph parse` on a wrong shape and
    /// `graph lint` past [`MAX_NODES`].
    pub fn from_value(value: &Value) -> Result<Graph> {
        let obj = value.as_object().ok_or_else(|| GraphError::Parse {
            what: "graph document".into(),
            detail: "top level is not an object".into(),
        })?;
        if obj.len() > MAX_NODES {
            return Err(lint(
                "",
                format!(
                    "graph has {} nodes, over the {MAX_NODES}-node bound",
                    obj.len()
                ),
            ));
        }
        let mut nodes = BTreeMap::new();
        for (id, node_value) in obj {
            let node_obj = node_value.as_object().ok_or_else(|| GraphError::Parse {
                what: "graph document".into(),
                detail: format!("node {id} is not an object"),
            })?;
            let class_type = node_obj
                .get("class_type")
                .and_then(Value::as_str)
                .ok_or_else(|| GraphError::Parse {
                    what: "graph document".into(),
                    detail: format!("node {id} has no string class_type"),
                })?
                .to_string();
            let inputs = match node_obj.get("inputs") {
                Some(Value::Object(map)) => map.clone(),
                _ => Map::new(),
            };
            nodes.insert(id.clone(), Node { class_type, inputs });
        }
        Ok(Graph {
            nodes,
            sha256: sha256_hex(canonical_json(value).as_bytes()),
        })
    }

    /// Node ids in deterministic execution order:
    /// numeric ids ascending, then non-numeric ids in
    /// byte order.
    pub fn ordered_ids(&self) -> Vec<&str> {
        let mut ids: Vec<&str> = self.nodes.keys().map(String::as_str).collect();
        ids.sort_by(|a, b| match (a.parse::<u64>(), b.parse::<u64>()) {
            (Ok(x), Ok(y)) => x.cmp(&y).then_with(|| a.cmp(b)),
            (Ok(_), Err(_)) => std::cmp::Ordering::Less,
            (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
            (Err(_), Err(_)) => a.cmp(b),
        });
        ids
    }

    /// The node with this id, if present.
    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.get(id)
    }
}

/// Serialise a JSON value under the identity
/// canonicalisation: object keys sorted recursively,
/// compact separators. Numbers keep serde_json's
/// rendering (integers exact, floats shortest-round-trip
/// — the same renderings the registry's recorded hashes
/// were computed over).
pub fn canonical_json(value: &Value) -> String {
    let mut out = String::new();
    write_canonical(value, &mut out);
    out
}

fn write_canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                // serde_json renders the key string with
                // the same escaping this writes for values.
                out.push_str(&serde_json::to_string(key).unwrap_or_default());
                out.push(':');
                write_canonical(&map[*key], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        other => {
            out.push_str(&serde_json::to_string(other).unwrap_or_default());
        }
    }
}

/// SHA-256 of a byte string, lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// SHA-256 of a file's bytes, lowercase hex, streamed so
/// multi-gigabyte artefacts never sit in memory.
///
/// # Errors
/// Returns `graph io` when the file cannot be read.
pub fn sha256_file(path: &std::path::Path) -> Result<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|e| crate::error::io_err("artefact", &e))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| crate::error::io_err("artefact", &e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Is this input value a link (`[node_id, slot]`)?
pub fn as_link(value: &Value) -> Option<(&str, usize)> {
    let arr = value.as_array()?;
    if arr.len() != 2 {
        return None;
    }
    let id = arr[0].as_str()?;
    let slot = arr[1].as_u64()? as usize;
    Some((id, slot))
}
