//! Freeze: validate, then stamp `freeze.hash` = SHA-256 of the
//! canonical bytes (document minus the freeze block). Twin freezes
//! of the same working document are byte-identical.

use crate::canonical::canonical_hash;
use crate::error::SegResult;
use crate::validate::validate;
use serde_json::{json, Value};

pub fn freeze_document(doc: &Value) -> SegResult<Value> {
    validate(doc)?;
    let mut out = doc.clone();
    let hash = canonical_hash(&out);
    out["freeze"] = json!({"hash": hash, "tool": "seg-player", "version": "0.1.0"});
    validate(&out)?;
    Ok(out)
}
