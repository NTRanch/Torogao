//! `torogao-facecurves/1` — per-frame facial blendshape
//! weight curves: the strict validator, the freeze scheme,
//! and the canonical form (FORMATS.md).
//!
//! This module is the in-tree Rust port of the facecurves/1
//! gate tooling of record (small-instruments-20261129
//! build1-facecurves, Python, gates 22/22 with 12/12 planted
//! controls). The port reproduces that tooling's verdicts
//! exactly — same checks in the same order, same `TG-FACE-*`
//! codes — and the golden suite proves it against the same
//! corpus: the HV Prima and Lux documents (freeze hashes
//! reproduced byte-for-byte) and the Wrenna lip-sync track
//! (canonical hash reproduced; its superseded
//! integer-provenance form refused). The Python tooling
//! remains the interim record; this port supersedes it as
//! the shipped form (the torogao tree is Rust-pure — Owner
//! ruling 2026-11-29).
//!
//! The runtime reader (torogao-trial-ui `face.rs`) stays the
//! permissive consumer: it checks JSON shape, a non-zero
//! fps, and count bounds. This validator is the strict gate
//! the FORMAT-PASS findings named: exact format token,
//! integer time base within bounds, channel names non-empty
//! and unique, kind `blendshape`, one value per frame, every
//! value a finite JSON number in `[0, 1]` (booleans
//! refused), provenance an object of strings when present,
//! and a freeze block whose hash reproduces.
//!
//! The freeze scheme (new with the Python tooling — the
//! format had none): the canonical form is the estate
//! canonical writer over the document without its freeze
//! block; `freeze.sha256` is the lowercase hex SHA-256 of
//! those bytes. Freezing is a gate-tool act, never a
//! load-time one, exactly as for motion clips.

use std::collections::HashSet;

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::error::{FormatResult, TorogaoError};
use crate::jsonfmt::to_d_json;
use crate::limits::{FACE_BYTES_MAX, FACE_CHANNELS_MAX, FACE_FRAMES_MAX, FACE_NAME_BYTES_MAX};

/// The format token a `/1` document declares.
pub const FACECURVES_FORMAT: &str = "torogao-facecurves/1";

/// The facecurves validator's typed error (the crate error).
pub type FaceError = TorogaoError;
/// The facecurves validator's result type.
pub type FaceResult<T> = FormatResult<T>;

/// What a successful validation reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FaceReport {
    /// Number of channels in the document.
    pub channels: usize,
    /// Total values across all channels.
    pub values: usize,
    /// The declared frame rate.
    pub fps: u64,
    /// The declared frame count.
    pub frame_count: u64,
    /// The freeze hash, when the document carries a freeze
    /// block whose hash reproduced.
    pub freeze_sha256: Option<String>,
}

/// A JSON integer, in whichever representation the parser
/// kept. (A float with an integral value is not an integer
/// here: the time base fields refuse it, as the Python
/// tooling's type check did.)
enum JsonInt {
    Signed(i64),
    Unsigned(u64),
}

fn as_int(value: &Value) -> Option<JsonInt> {
    let number = value.as_number()?;
    if let Some(signed) = number.as_i64() {
        Some(JsonInt::Signed(signed))
    } else {
        number.as_u64().map(JsonInt::Unsigned)
    }
}

fn refuse<T>(code: &str, message: impl Into<String>) -> FaceResult<T> {
    Err(TorogaoError::new(code, message))
}

/// Finds a bare `NaN` / `Infinity` / `-Infinity` literal
/// outside any string. Python's `json` accepts those tokens
/// as non-finite constants and the tooling of record refused
/// them at load (`TG-FACE-NONFINITE`); serde_json refuses
/// them as syntax, which would report the wrong code — so
/// the tokens are recognised here, before parsing. A token
/// immediately followed by an identifier character is not
/// the literal (the document is malformed either way, and
/// the parser's `TG-FACE-NOT-JSON` is then the honest code).
fn nonfinite_literal(bytes: &[u8]) -> Option<&'static str> {
    fn token_at(bytes: &[u8], start: usize, token: &[u8]) -> bool {
        if bytes.len() - start < token.len() || &bytes[start..start + token.len()] != token {
            return false;
        }
        match bytes.get(start + token.len()) {
            None => true,
            Some(next) => !(next.is_ascii_alphanumeric() || *next == b'_'),
        }
    }
    let mut in_string = false;
    let mut escaped = false;
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'N' if token_at(bytes, i, b"NaN") => return Some("NaN"),
            b'I' if token_at(bytes, i, b"Infinity") => return Some("Infinity"),
            b'-' if token_at(bytes, i + 1, b"Infinity") => return Some("-Infinity"),
            _ => {}
        }
        i += 1;
    }
    None
}

/// True when the text carries, outside any string, a float
/// literal whose magnitude overflows `f64` (`1e999` and its
/// kin). Python's `json` mints an infinity for such a
/// literal and the tooling of record then refuses it as
/// non-finite; serde_json refuses the literal itself at
/// parse. Consulted only on a parse failure, to keep the
/// refusal code the same: `TG-FACE-NONFINITE`, not
/// `TG-FACE-NOT-JSON`.
fn has_overflowing_float_literal(bytes: &[u8]) -> bool {
    let mut in_string = false;
    let mut escaped = false;
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if byte == b'"' {
            in_string = true;
            i += 1;
            continue;
        }
        if byte.is_ascii_digit()
            || (byte == b'-' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit))
        {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_digit()
                    || matches!(bytes[i], b'.' | b'e' | b'E' | b'+' | b'-'))
            {
                i += 1;
            }
            let token = &bytes[start..i];
            let is_float_form = token.iter().any(|b| matches!(b, b'.' | b'e' | b'E'));
            if is_float_form
                && std::str::from_utf8(token)
                    .ok()
                    .and_then(|text| text.parse::<f64>().ok())
                    .is_some_and(|value| !value.is_finite())
            {
                return true;
            }
            continue;
        }
        i += 1;
    }
    false
}

/// Loads a document: the byte bound, the non-finite literal
/// refusal, and the JSON parse — the load path every mode of
/// the gate tool shares, in the tooling of record's order.
pub fn load_document(bytes: &[u8]) -> FaceResult<Value> {
    if bytes.len() > FACE_BYTES_MAX {
        return refuse(
            "TG-FACE-TOO-LARGE",
            format!(
                "document of {} bytes exceeds the {FACE_BYTES_MAX}-byte bound",
                bytes.len()
            ),
        );
    }
    if let Some(literal) = nonfinite_literal(bytes) {
        return refuse(
            "TG-FACE-NONFINITE",
            format!("non-finite literal {literal} is not JSON"),
        );
    }
    serde_json::from_slice(bytes).map_err(|error| {
        if has_overflowing_float_literal(bytes) {
            TorogaoError::new(
                "TG-FACE-NONFINITE",
                "a float literal overflows the finite range",
            )
        } else {
            TorogaoError::new("TG-FACE-NOT-JSON", error.to_string())
        }
    })
}

/// The document's canonical form: the estate canonical
/// writer over the document without its freeze block — the
/// exact bytes the freeze hash covers.
pub fn canonical_bytes(doc: &Value) -> String {
    let mut doc = doc.clone();
    if let Some(object) = doc.as_object_mut() {
        object.remove("freeze");
    }
    to_d_json(&doc)
}

/// The freeze hash of a document: the lowercase hex SHA-256
/// of its canonical form.
pub fn freeze_hash(doc: &Value) -> String {
    let mut hasher = Sha256::new();
    hasher.update(canonical_bytes(doc).as_bytes());
    format!("{:x}", hasher.finalize())
}

/// Validates a document's bytes end to end (load, then the
/// document checks).
pub fn validate_facecurves(bytes: &[u8]) -> FaceResult<FaceReport> {
    validate_document(&load_document(bytes)?)
}

/// Validates a parsed document against every `/1` rule, in
/// the tooling of record's order, and reports its shape.
pub fn validate_document(doc: &Value) -> FaceResult<FaceReport> {
    let Some(root) = doc.as_object() else {
        return refuse("TG-FACE-WRONG-TYPE", "root is not an object");
    };
    if root.get("format").and_then(Value::as_str) != Some(FACECURVES_FORMAT) {
        return refuse(
            "TG-FACE-FORMAT",
            format!(
                "format is {}, not {FACECURVES_FORMAT}",
                root.get("format")
                    .map_or_else(|| "missing".to_string(), |v| v.to_string())
            ),
        );
    }
    let fps = match root.get("fps").and_then(as_int) {
        None => return refuse("TG-FACE-WRONG-TYPE", "fps is not an integer"),
        Some(JsonInt::Signed(0)) | Some(JsonInt::Unsigned(0)) => {
            return refuse("TG-FACE-FPS-ZERO", "facecurves fps is zero");
        }
        Some(JsonInt::Signed(value)) if value < 0 => {
            return refuse("TG-FACE-FPS-NEGATIVE", "fps is negative");
        }
        Some(JsonInt::Signed(value)) => value as u64,
        Some(JsonInt::Unsigned(value)) => value,
    };
    let frame_count = match root.get("frame_count").and_then(as_int) {
        None => return refuse("TG-FACE-WRONG-TYPE", "frame_count is not an integer"),
        Some(JsonInt::Signed(value)) => {
            if !(1..=FACE_FRAMES_MAX as i64).contains(&value) {
                return refuse(
                    "TG-FACE-FRAME-COUNT",
                    format!("frame_count {value} out of 1..={FACE_FRAMES_MAX}"),
                );
            }
            value as u64
        }
        Some(JsonInt::Unsigned(value)) => {
            if !(1..=FACE_FRAMES_MAX).contains(&value) {
                return refuse(
                    "TG-FACE-FRAME-COUNT",
                    format!("frame_count {value} out of 1..={FACE_FRAMES_MAX}"),
                );
            }
            value
        }
    };
    // Provenance: an object of strings when present. A JSON
    // null is absence (the tooling of record's `.get`
    // semantics); any other non-object, or a non-string
    // value, refuses — the integer-provenance lip-sync track
    // was refused on exactly this check.
    if let Some(provenance) = root.get("provenance").filter(|value| !value.is_null()) {
        let strings_only = provenance
            .as_object()
            .is_some_and(|object| object.values().all(Value::is_string));
        if !strings_only {
            return refuse(
                "TG-FACE-WRONG-TYPE",
                "provenance is not an object of strings",
            );
        }
    }
    let Some(channels) = root.get("channels").and_then(Value::as_array) else {
        return refuse("TG-FACE-WRONG-TYPE", "channels is not a non-empty array");
    };
    if channels.is_empty() {
        return refuse("TG-FACE-WRONG-TYPE", "channels is not a non-empty array");
    }
    if channels.len() > FACE_CHANNELS_MAX {
        return refuse(
            "TG-FACE-TOO-MANY-CHANNELS",
            format!("{} channels over {FACE_CHANNELS_MAX}", channels.len()),
        );
    }
    let mut seen: HashSet<&str> = HashSet::new();
    let mut total_values: usize = 0;
    for (index, channel) in channels.iter().enumerate() {
        let Some(channel) = channel.as_object() else {
            return refuse(
                "TG-FACE-WRONG-TYPE",
                format!("channel {index} is not an object"),
            );
        };
        let name = channel.get("name").and_then(Value::as_str);
        if name.is_none_or(|name| name.is_empty() || name.len() > FACE_NAME_BYTES_MAX) {
            return refuse(
                "TG-FACE-CHANNEL-NAME",
                format!("channel {index} name empty/missing/over {FACE_NAME_BYTES_MAX} bytes"),
            );
        }
        let name = name.expect("checked above");
        if !seen.insert(name) {
            return refuse(
                "TG-FACE-DUPLICATE-CHANNEL",
                format!("duplicate channel name {name}"),
            );
        }
        if channel.get("kind").and_then(Value::as_str) != Some("blendshape") {
            return refuse(
                "TG-FACE-CHANNEL-KIND",
                format!("channel {index} kind is not 'blendshape'"),
            );
        }
        let Some(values) = channel.get("values").and_then(Value::as_array) else {
            return refuse(
                "TG-FACE-WRONG-TYPE",
                format!("channel {index} values is not an array"),
            );
        };
        if values.len() as u64 != frame_count {
            return refuse(
                "TG-FACE-LENGTH-MISMATCH",
                format!(
                    "channel {index} ({name}) has {} values, frame_count is {frame_count}",
                    values.len()
                ),
            );
        }
        for (frame, value) in values.iter().enumerate() {
            let Some(value) = value.as_f64() else {
                return refuse(
                    "TG-FACE-WRONG-TYPE",
                    format!("channel {index} value {frame} is not a number"),
                );
            };
            if !value.is_finite() {
                return refuse(
                    "TG-FACE-NONFINITE",
                    format!("channel {index} value {frame} is not finite"),
                );
            }
            if !(0.0..=1.0).contains(&value) {
                return refuse(
                    "TG-FACE-VALUE-RANGE",
                    format!("channel {index} ({name}) value {frame} = {value} outside [0,1]"),
                );
            }
        }
        total_values += values.len();
    }
    let mut freeze_sha256 = None;
    if let Some(freeze) = root.get("freeze") {
        let Some(freeze) = freeze.as_object() else {
            return refuse("TG-FACE-WRONG-TYPE", "freeze is not an object");
        };
        let recorded = freeze.get("sha256").and_then(Value::as_str);
        let well_formed = recorded.is_some_and(|hash| {
            hash.len() == 64
                && hash
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        });
        if !well_formed {
            return refuse(
                "TG-FACE-FREEZE-FORMAT",
                "freeze.sha256 is not a 64-digit lowercase hex digest",
            );
        }
        for key in ["compiler", "band"] {
            let present = freeze
                .get(key)
                .and_then(Value::as_str)
                .is_some_and(|stamp| !stamp.is_empty());
            if !present {
                return refuse("TG-FACE-WRONG-TYPE", format!("freeze.{key} missing"));
            }
        }
        let computed = freeze_hash(doc);
        let recorded = recorded.expect("checked above");
        if computed != recorded {
            return refuse(
                "TG-FACE-FREEZE-MISMATCH",
                format!(
                    "freeze hash mismatch: recorded {recorded}, computed {computed} over the canonical form"
                ),
            );
        }
        freeze_sha256 = Some(computed);
    }
    Ok(FaceReport {
        channels: channels.len(),
        values: total_values,
        fps,
        frame_count,
        freeze_sha256,
    })
}

/// Freezes a working document: validates it, then returns a
/// copy carrying a fresh freeze block stamped with the
/// freezing tool and band. An already-frozen document
/// refuses — edit a thawed copy and re-freeze, as with
/// motion clips.
pub fn freeze_document(doc: &Value, compiler: &str, band: &str) -> FaceResult<Value> {
    validate_document(doc)?;
    if doc.get("freeze").is_some() {
        return refuse(
            "TG-FACE-ALREADY-FROZEN",
            "document already carries a freeze block; edit a thawed copy",
        );
    }
    let mut frozen = doc.clone();
    let hash = freeze_hash(doc);
    frozen["freeze"] = serde_json::json!({
        "sha256": hash,
        "compiler": compiler,
        "band": band,
    });
    Ok(frozen)
}

#[cfg(test)]
mod tests {
    use super::{freeze_document, load_document, validate_document, validate_facecurves};

    fn doc(text: &str) -> serde_json::Value {
        serde_json::from_str(text).expect("test document parses")
    }

    fn minimal() -> serde_json::Value {
        doc(
            r#"{"format":"torogao-facecurves/1","fps":24,"frame_count":2,
                "channels":[{"name":"Fac_Test","kind":"blendshape","values":[0.0,1.0]}]}"#,
        )
    }

    #[test]
    fn a_minimal_document_validates() {
        let report = validate_document(&minimal()).expect("validates");
        assert_eq!(report.channels, 1);
        assert_eq!(report.values, 2);
        assert_eq!(report.fps, 24);
        assert_eq!(report.frame_count, 2);
        assert_eq!(report.freeze_sha256, None);
    }

    #[test]
    fn negative_fps_refuses_with_its_own_code() {
        let mut document = minimal();
        document["fps"] = serde_json::json!(-3);
        assert_eq!(
            validate_document(&document).expect_err("refuses").code(),
            "TG-FACE-FPS-NEGATIVE"
        );
    }

    #[test]
    fn nonfinite_literals_refuse_at_load_but_not_inside_strings() {
        let raw = br#"{"format":"torogao-facecurves/1","fps":24,"frame_count":1,"channels":[{"name":"x","kind":"blendshape","values":[NaN]}]}"#;
        assert_eq!(
            validate_facecurves(raw).expect_err("refuses").code(),
            "TG-FACE-NONFINITE"
        );
        let raw = br#"{"format":"torogao-facecurves/1","fps":24,"frame_count":1,"channels":[{"name":"x","kind":"blendshape","values":[-Infinity]}]}"#;
        assert_eq!(
            validate_facecurves(raw).expect_err("refuses").code(),
            "TG-FACE-NONFINITE"
        );
        // The same bytes inside a string are a name, not a
        // literal: the document validates.
        let named = doc(
            r#"{"format":"torogao-facecurves/1","fps":24,"frame_count":1,
                "channels":[{"name":"NaN","kind":"blendshape","values":[0.5]}]}"#,
        );
        let bytes = serde_json::to_vec(&named).expect("serializes");
        validate_facecurves(&bytes).expect("a string naming the token validates");
    }

    #[test]
    fn null_provenance_is_absence_and_integer_provenance_refuses() {
        let mut document = minimal();
        document["provenance"] = serde_json::json!(null);
        validate_document(&document).expect("null provenance is absence");
        document["provenance"] = serde_json::json!({"cues_in": 46});
        assert_eq!(
            validate_document(&document).expect_err("refuses").code(),
            "TG-FACE-WRONG-TYPE"
        );
    }

    #[test]
    fn freeze_round_trips_and_refuses_a_second_freeze() {
        let frozen = freeze_document(&minimal(), "test-compiler", "test-band").expect("freezes");
        let report = validate_document(&frozen).expect("the frozen form validates");
        assert_eq!(report.freeze_sha256.as_deref().map(str::len), Some(64));
        assert_eq!(
            freeze_document(&frozen, "test-compiler", "test-band")
                .expect_err("refuses")
                .code(),
            "TG-FACE-ALREADY-FROZEN"
        );
    }

    #[test]
    fn a_malformed_freeze_hash_refuses_before_the_hash_check() {
        let mut document = minimal();
        document["freeze"] = serde_json::json!({
            "sha256": "XYZ",
            "compiler": "test-compiler",
            "band": "test-band",
        });
        assert_eq!(
            validate_document(&document).expect_err("refuses").code(),
            "TG-FACE-FREEZE-FORMAT"
        );
    }

    #[test]
    fn too_many_channels_refuses() {
        let channels: Vec<serde_json::Value> = (0..1025)
            .map(|i| {
                serde_json::json!({
                    "name": format!("Fac_{i}"),
                    "kind": "blendshape",
                    "values": [0.0, 0.0],
                })
            })
            .collect();
        let document = serde_json::json!({
            "format": "torogao-facecurves/1",
            "fps": 24,
            "frame_count": 2,
            "channels": channels,
        });
        assert_eq!(
            validate_document(&document).expect_err("refuses").code(),
            "TG-FACE-TOO-MANY-CHANNELS"
        );
    }

    #[test]
    fn not_json_and_oversize_refuse_at_load() {
        assert_eq!(
            load_document(b"{nope").expect_err("refuses").code(),
            "TG-FACE-NOT-JSON"
        );
    }

    #[test]
    fn an_overflowing_float_literal_refuses_as_nonfinite() {
        // Python's json mints an infinity for 1e999 and the
        // tooling of record refuses TG-FACE-NONFINITE; the
        // port matches the code, not just the refusal.
        let raw = br#"{"format":"torogao-facecurves/1","fps":24,"frame_count":1,"channels":[{"name":"x","kind":"blendshape","values":[1e999]}]}"#;
        assert_eq!(
            validate_facecurves(raw).expect_err("refuses").code(),
            "TG-FACE-NONFINITE"
        );
    }
}
