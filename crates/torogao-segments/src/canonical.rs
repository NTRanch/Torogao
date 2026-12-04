//! Canonical form and hashing, same discipline as cinematic-core
//! SPEC §2: document minus its top-level `freeze` block, sorted
//! object keys (serde_json without `preserve_order` stores objects
//! in a BTreeMap), compact separators, shortest-round-trip floats.
//! `float_roundtrip` is load-bearing (cinematic-core Defect D2).

use serde_json::Value;
use sha2::{Digest, Sha256};

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

pub fn canonical_value(doc: &Value) -> Value {
    let mut clone = doc.clone();
    if let Some(obj) = clone.as_object_mut() {
        obj.remove("freeze");
    }
    clone
}

pub fn canonical_bytes(doc: &Value) -> Vec<u8> {
    serde_json::to_vec(&canonical_value(doc)).expect("serialising a Value cannot fail")
}

pub fn canonical_hash(doc: &Value) -> String {
    sha256_hex(&canonical_bytes(doc))
}

pub fn serialize_canonical(doc: &Value) -> String {
    serde_json::to_string(doc).expect("serialising a Value cannot fail")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keys_sorted_and_freeze_stripped() {
        let doc = json!({"b": 1, "a": 2, "freeze": {"hash": "x"}});
        assert_eq!(canonical_bytes(&doc), br#"{"a":2,"b":1}"#.to_vec());
    }
}
