//! Canonical byte form and freeze hashes for prop documents.
//!
//! The dialect is the artefacts' own (level-record/1 DESIGN
//! section 1; the boudoir V1 two-dialect finding): object keys
//! sorted, compact separators, standard string escapes with NO
//! slash escaping, floats in shortest round-trip decimal form.
//! SHA-256 over these bytes is a document's freeze hash.
//!
//! This deliberately differs from `torogao_format::jsonfmt`
//! (the D-reference dialect: `%.18g` floats, slash-escaped
//! strings). A prop record's freeze is cited by level-record
//! placements (`expect_freeze`) and by boudoir-shaped enrolment
//! entries; both of those surfaces live in the artefacts'
//! dialect. Recorded as reconciliation R-3 in the G-P1 record:
//! G-P0 section 4's `%.18g` wording is superseded for the
//! freeze surface by the landed level-record design.

use serde_json::Value;
use sha2::Digest;

use crate::refusal::{R, Refusal};

/// Maximum accepted input document size, in bytes. Prop
/// documents are hand-scale records; anything larger is not a
/// prop document and is refused before parsing.
pub const INPUT_BYTES_MAX: usize = 4_194_304;

/// Parses a JSON document with a size bound. Parse failures and
/// oversize inputs are `PRP-INPUT` refusals.
pub fn parse_document(text: &str) -> R<Value> {
    if text.len() > INPUT_BYTES_MAX {
        return Err(Refusal::new(
            "PRP-INPUT",
            format!(
                "input is {} bytes, over the {INPUT_BYTES_MAX}-byte bound",
                text.len()
            ),
        ));
    }
    serde_json::from_str::<Value>(text)
        .map_err(|e| Refusal::new("PRP-INPUT", format!("invalid JSON: {e}")))
}

/// Serializes a value in the canonical byte form.
pub fn canonical_string(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out);
    out
}

/// The freeze hash of a document: SHA-256, lowercase hex, over
/// its canonical bytes.
pub fn freeze_hex(value: &Value) -> String {
    let bytes = canonical_string(value);
    let digest = sha2::Sha256::digest(bytes.as_bytes());
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn write_value(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => write_number(number, out),
        Value::String(text) => write_string(text, out),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_value(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            // Sorted at write time: serde_json map iteration
            // order is not a contract (the preserve_order
            // feature may be unified on by another crate).
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            out.push('{');
            for (index, (key, item)) in entries.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_string(key, out);
                out.push(':');
                write_value(item, out);
            }
            out.push('}');
        }
    }
}

fn write_number(number: &serde_json::Number, out: &mut String) {
    if let Some(v) = number.as_i64() {
        out.push_str(&v.to_string());
    } else if let Some(v) = number.as_u64() {
        out.push_str(&v.to_string());
    } else if let Some(v) = number.as_f64() {
        out.push_str(&fmt_f64(v));
    } else {
        // A serde_json Number always holds one of the three
        // forms above; this arm is unreachable by construction.
        out.push_str("null");
    }
}

/// Shortest round-trip decimal for a finite f64, with `.0`
/// appended when the rendering is integral, so a float never
/// collapses to an integer literal. Rust's `Display` for f64
/// already produces the shortest round-trip decimal and never
/// uses an exponent, which is exactly this dialect's float
/// form.
pub fn fmt_f64(v: f64) -> String {
    assert!(v.is_finite(), "canonical form has no non-finite floats");
    let rendered = format!("{v}");
    if rendered.contains('.') {
        rendered
    } else {
        format!("{rendered}.0")
    }
}

fn write_string(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            ch if (ch as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", ch as u32));
            }
            // Note: `/` is NOT escaped in this dialect.
            ch => out.push(ch),
        }
    }
    out.push('"');
}
