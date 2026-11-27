//! Edit jobs: the primo-local edit route, as data.
//!
//! An edit takes one filed candidate and an instruction, and
//! runs it through the primo-local edit route (Qwen-Image-2.1
//! via `edit-local.py` on primo) — reached only as a governed
//! engine behind the facade, never by a direct phone→ComfyUI
//! path (ARCHITECTURE §2/§4). The edit document is hash-pinned
//! exactly like the generation workflow: the client sends the
//! document's SHA-256 with the submission and the facade
//! recomputes it, so a document altered in transit does not
//! run (the approval/hash discipline, generalised per
//! ARCHITECTURE §7).
//!
//! Modes, with their honest labels — the UI shows these
//! strings, not marketing names:
//! - Faithful (default): no LoRA, 20 steps, cfg 4. The
//!   chain-safe path; the only mode a chain may build on.
//! - Turbo: omni-turbo LoRA, 8 steps. Fast, but small props
//!   may relocate — NOT chain-safe; never chain from a turbo
//!   output without a verdict read.
//! - Omni is NOT offered: its proof strike failed as an edit
//!   tool (it re-composed the frame — identity and prop
//!   persistence failed), and the verdict stands until
//!   re-proven (ARCHITECTURE §4). There is deliberately no
//!   Omni variant in this enum.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::client::GenError;

/// Longest edit instruction accepted, in bytes — the same
/// cap as a generation scene prompt.
pub const INSTRUCTION_BYTES_MAX: usize = 2000;
/// Largest feather (px) an auto-mask composite may use.
pub const FEATHER_MAX: u32 = 64;

/// The licence fence that rides with every edit artefact:
/// the edit route's LoRAs are Qwen-Image-2.1 derivatives
/// under the Qwen Research License — non-commercial research
/// / internal use only; nothing produced with them is
/// redistributed, shipped, or monetised. Provenance
/// WATCH-grade (edit route RECORD, 2026-11-27).
pub const LICENCE_FENCE: &str = "Edit route licence fence: Qwen-Image-2.1 derivatives under the \
Qwen Research License — non-commercial research / internal use only; nothing produced with them \
is redistributed, shipped, or monetised. Provenance WATCH-grade.";

/// How an edit runs on the edit route.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EditMode {
    /// No LoRA, 20 steps, cfg 4 — the default, chain-safe.
    Faithful,
    /// Omni-turbo LoRA, 8 steps — fast, NOT chain-safe.
    Turbo,
}

impl EditMode {
    /// The wire name (also the driver's flag vocabulary).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Faithful => "faithful",
            Self::Turbo => "turbo",
        }
    }

    /// Parse a wire name. Anything else — including "omni" —
    /// is refused: unlisted modes do not run.
    pub fn parse(text: &str) -> Result<Self, GenError> {
        match text {
            "faithful" => Ok(Self::Faithful),
            "turbo" => Ok(Self::Turbo),
            other => Err(GenError::BadRequest(format!(
                "edit mode {other:?} is not offered (faithful is the default; turbo is labelled not-chain-safe; omni is not offered — its proof failed)"
            ))),
        }
    }

    /// The honest label the shells show beside the mode.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Faithful => "Faithful — the chain-safe edit (default)",
            Self::Turbo => "Turbo — fast, NOT chain-safe (props may move)",
        }
    }

    /// The driver flag for this mode (`None` = faithful's
    /// no-flag default).
    pub fn driver_flag(&self) -> Option<&'static str> {
        match self {
            Self::Faithful => None,
            Self::Turbo => Some("--turbo"),
        }
    }
}

/// Compositing choice for an edit: the edit re-renders the
/// whole frame, so compositing pastes the edit back only
/// inside a mask and leaves the rest of the canvas
/// pixel-exact (the edit route's unchanged-region cure).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MaskMode {
    /// No compositing: the whole re-rendered frame lands.
    None,
    /// The region is derived from the canvas/edit diff and
    /// the edit is composited under it, feathered.
    Auto,
}

/// A full mask specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaskSpec {
    /// Which mask, if any.
    pub mode: MaskMode,
    /// Feather width in pixels for the composite boundary.
    pub feather: u32,
}

impl Default for MaskSpec {
    fn default() -> Self {
        Self {
            mode: MaskMode::None,
            feather: 8,
        }
    }
}

impl MaskSpec {
    /// Check the spec against its bounds.
    pub fn validate(&self) -> Result<(), GenError> {
        if self.feather > FEATHER_MAX {
            return Err(GenError::BadRequest(format!(
                "feather {} exceeds {FEATHER_MAX}px",
                self.feather
            )));
        }
        Ok(())
    }

    /// One-line summary for provenance strings.
    pub fn describe(&self) -> String {
        match self.mode {
            MaskMode::None => "no mask (whole-frame edit)".to_string(),
            MaskMode::Auto => format!("auto-mask composite, feather {}px", self.feather),
        }
    }
}

/// Build the edit document for one edit job. The document is
/// the contract the facade validates: instruction, mode,
/// seed, the source image's SHA-256 (the facade checks the
/// uploaded bytes against it), and the mask spec.
pub fn build_edit_document(
    instruction: &str,
    mode: EditMode,
    seed: u64,
    source_sha256: &str,
    mask: MaskSpec,
) -> Value {
    json!({
        "kind": "edit",
        "version": 1,
        "instruction": instruction,
        "mode": mode.as_str(),
        "seed": seed,
        "source_sha256": source_sha256,
        "mask": {
            "mode": match mask.mode {
                MaskMode::None => "none",
                MaskMode::Auto => "auto",
            },
            "feather": mask.feather,
        },
    })
}

/// The canonical serialization of an edit document — the
/// bytes the approval hash covers (sorted-key JSON, as with
/// the generation workflow).
pub fn canonical_edit_bytes(document: &Value) -> Vec<u8> {
    serde_json::to_vec(document).unwrap_or_default()
}

/// SHA-256 of the canonical edit-document bytes, lowercase
/// hex. The client sends this with the submission; the
/// facade recomputes it over the document it received.
pub fn edit_document_sha256(document: &Value) -> String {
    sha256_hex(&canonical_edit_bytes(document))
}

/// SHA-256 of arbitrary bytes, lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Minimal base64 encoder (standard alphabet, padded) — the
/// wire encoding for image bytes in edit submissions.
pub fn base64_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = u32::from_be_bytes([0, b[0], b[1], b[2]]);
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// Minimal base64 decoder; `None` on any off-alphabet byte
/// or an empty input.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    fn value_of(b: u8) -> Option<u32> {
        match b {
            b'A'..=b'Z' => Some(u32::from(b - b'A')),
            b'a'..=b'z' => Some(u32::from(b - b'a') + 26),
            b'0'..=b'9' => Some(u32::from(b - b'0') + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if bytes.is_empty() || bytes.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        let pad = chunk.iter().filter(|&&b| b == b'=').count();
        let mut n: u32 = 0;
        for (i, &b) in chunk.iter().enumerate() {
            let v = if b == b'=' { 0 } else { value_of(b)? };
            n |= v << (18 - 6 * i);
        }
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faithful_is_the_default_and_turbo_carries_its_label() {
        assert_eq!(EditMode::Faithful.as_str(), "faithful");
        assert_eq!(EditMode::Faithful.driver_flag(), None);
        assert_eq!(EditMode::Turbo.driver_flag(), Some("--turbo"));
        assert!(EditMode::Turbo.label().contains("NOT chain-safe"));
    }

    #[test]
    fn omni_is_not_offered() {
        // The proof verdict stands: omni re-composed the
        // frame instead of editing it. Parsing its name is a
        // refusal, not a mode.
        assert!(EditMode::parse("omni").is_err());
        assert!(EditMode::parse("Faithful").is_err());
        assert_eq!(EditMode::parse("faithful").ok(), Some(EditMode::Faithful));
        assert_eq!(EditMode::parse("turbo").ok(), Some(EditMode::Turbo));
    }

    #[test]
    fn edit_document_hash_is_stable_and_content_sensitive() {
        let a = build_edit_document(
            "widen the straps",
            EditMode::Faithful,
            7,
            "ab",
            MaskSpec::default(),
        );
        let b = build_edit_document(
            "widen the straps",
            EditMode::Faithful,
            7,
            "ab",
            MaskSpec::default(),
        );
        let c = build_edit_document(
            "widen the straps",
            EditMode::Turbo,
            7,
            "ab",
            MaskSpec::default(),
        );
        assert_eq!(edit_document_sha256(&a), edit_document_sha256(&b));
        assert_ne!(edit_document_sha256(&a), edit_document_sha256(&c));
        assert_eq!(edit_document_sha256(&a).len(), 64);
    }

    #[test]
    fn mask_bounds_are_enforced() {
        assert!(
            MaskSpec {
                mode: MaskMode::Auto,
                feather: FEATHER_MAX,
            }
            .validate()
            .is_ok()
        );
        assert!(
            MaskSpec {
                mode: MaskMode::Auto,
                feather: FEATHER_MAX + 1,
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn base64_round_trips() {
        for data in [
            vec![1],
            vec![1, 2],
            vec![1, 2, 3],
            (0u8..=255).collect::<Vec<_>>(),
        ] {
            assert_eq!(base64_decode(&base64_encode(&data)), Some(data));
        }
        assert_eq!(base64_decode("not base64!!"), None);
        assert_eq!(base64_decode(""), None);
    }
}
