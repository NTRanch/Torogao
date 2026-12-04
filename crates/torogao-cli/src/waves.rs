//! The wave/1 tool family (T7 tranche 3 landing): the B3
//! encounter/wave evaluator's three tools, landed from the
//! `wave-mcp` seat server (T7 tranche 3) over the bundled
//! `wave1` crate (`crates/torogao-wave`).
//!
//! The seat surface's contract is unchanged: the same tool
//! names, the same `{document}` argument (the format's text
//! form, exactly as the `wave1` CLI reads it), and domain
//! refusals carrying exactly the text the `wave1` CLI prints
//! to stderr — `parse: …` for parse failures, `refused: …`
//! for validation failures. The envelope adaptations are the
//! house ones: this registry's results are payload JSON, so
//! the census / canonical texts ride in the payload (`census`
//! / `canonical`) beside their sha256 digests, and the typed
//! failure carries a code where the seat wire carried text
//! only — WAVE-PARSE / WAVE-REFUSED / WAVE-TOO-LARGE, in the
//! SEG-* shape; the message field is the CLI's text,
//! unchanged.
//!
//! The one shape difference between the CLI and every tool
//! face is roundtrip: the CLI encodes "not byte-identical"
//! as exit 1 + `differs`, because a CLI has only exit codes;
//! the tools return the canonical text with the verdict as
//! data (`byte_identical`). Same semantics, strictly more
//! information.
//!
//! All three tools are pure functions over the caller's
//! document: no state, no writes. Inputs are bounded:
//! documents over 262,144 bytes are refused by name before
//! parsing (the seat bound).

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::registry::ToolResult;

/// Bounded inputs: a wave/1 document is a small authoring
/// record. Anything larger is refused by name before parsing
/// (the wave-mcp seat bound).
const MAX_DOCUMENT_BYTES: usize = 262_144;

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// The document argument, or the registry's typed
/// invalid-arguments failure.
fn document_arg(args: &Value) -> Result<String, ToolResult> {
    crate::registry::string_arg(args, "document")
}

/// The bound + parse gate shared by all three tools. Parse
/// failures refuse with the CLI's `parse: …` text.
fn parse_document(document: &str) -> Result<wave1::Encounter, ToolResult> {
    if document.len() > MAX_DOCUMENT_BYTES {
        return Err(ToolResult::fail(
            "WAVE-TOO-LARGE",
            &format!(
                "document too large: {} bytes (bound is {} bytes)",
                document.len(),
                MAX_DOCUMENT_BYTES
            ),
        ));
    }
    wave1::parse(document)
        .map_err(|error| ToolResult::fail("WAVE-PARSE", &format!("parse: {error}")))
}

/// A validation refusal with the CLI's `refused: …` text.
fn refused(error: wave1::Error) -> ToolResult {
    ToolResult::fail("WAVE-REFUSED", &format!("refused: {error}"))
}

/// `encounter_wave_validate`: parse + validate a wave/1
/// encounter document against the ratified format rules.
pub fn tool_encounter_wave_validate(args: &Value) -> ToolResult {
    let document = match document_arg(args) {
        Ok(document) => document,
        Err(err) => return err,
    };
    let encounter = match parse_document(&document) {
        Ok(encounter) => encounter,
        Err(err) => return err,
    };
    match encounter.validate() {
        Ok(()) => ToolResult::ok(json!({"name": encounter.name, "valid": true})),
        Err(error) => refused(error),
    }
}

/// `encounter_wave_census`: parse, validate, and
/// deterministically simulate a wave/1 encounter; the census
/// text returns verbatim in the payload, with its sha256.
pub fn tool_encounter_wave_census(args: &Value) -> ToolResult {
    let document = match document_arg(args) {
        Ok(document) => document,
        Err(err) => return err,
    };
    let encounter = match parse_document(&document) {
        Ok(encounter) => encounter,
        Err(err) => return err,
    };
    match wave1::census(&encounter) {
        Ok(text) => ToolResult::ok(json!({
            "census": text,
            "census_sha256": sha256_hex(text.as_bytes()),
            "mode": encounter.mode.as_str(),
            "name": encounter.name,
        })),
        Err(error) => refused(error),
    }
}

/// `encounter_wave_roundtrip`: parse a wave/1 document and
/// return its canonical form, with the byte-identity verdict
/// as data.
pub fn tool_encounter_wave_roundtrip(args: &Value) -> ToolResult {
    let document = match document_arg(args) {
        Ok(document) => document,
        Err(err) => return err,
    };
    let encounter = match parse_document(&document) {
        Ok(encounter) => encounter,
        Err(err) => return err,
    };
    let canonical = encounter.to_canonical();
    ToolResult::ok(json!({
        "byte_identical": canonical == document,
        "canonical": canonical,
        "canonical_sha256": sha256_hex(canonical.as_bytes()),
    }))
}
