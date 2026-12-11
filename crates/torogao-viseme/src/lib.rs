//! torogao-viseme: lip sync for Torogao, baked at
//! authoring time.
//!
//! Rhubarb Lip Sync (DanielSWolf) is the estate's adopted
//! oracle for lip sync (survey row #16, D-746): it
//! analyses an existing recording and emits timed
//! mouth-shape cues (A–H + X). Rhubarb is an
//! authoring-time tool only — nothing shipped depends on
//! it. This crate is the deterministic half of the pair:
//! it parses a Rhubarb cue file (`cue`), resolves every
//! shape through the versioned mapping table (`map`,
//! `torogao-viseme-map/1`) onto the governed Fac_ mouth
//! morph channels, and bakes a 60 Hz scalar track
//! (`bake`) in the shape of the motion-clip spec's face
//! group (§4.3), with the spec's provenance block (§6)
//! naming this converter and the cue file's hash.
//!
//! Same cue file in, byte-identical track out: the bake
//! law is stated in full in `bake`, and the determinism
//! is proven by the test suite's double-run hash check.
//!
//! Voice generation is tabled (D-481) and nothing here
//! synthesises speech; the oracle consumes recordings
//! that already exist, and this crate consumes the
//! oracle's cue files. Audio is handled as files, never
//! played (the audio silence rule).
//!
//! Since the pyoko adoption (2026-12-03) the crate
//! carries a second converter (`pyoko`,
//! `torogao-pyoko/1`): pyoko 0.5.0's IR documents convert
//! through the `torogao-pyoko-map/1` table into the same
//! 60 Hz track shape, so both lip-sync routes land in
//! the runtime as the same kind of document. The spike
//! and adoption record live in
//! `~/workspace/pyoko-spike-20261203/`.
//!
//! Since the ALSP adoption (2026-12-10) the crate
//! carries a third converter (`alsp`, `torogao-alsp/1`),
//! adapted from Audio Lip Sync Pro 0.1.3
//! ("Audio2Blendshapes", MIT © 2024 Nick Fisher /
//! Avinium): the native WavLM/UNet predictor's raw
//! 61-channel LiveLink stream — produced at authoring
//! time by the sibling `torogao-alsp-oracle` crate over
//! models the estate model gate verified before first
//! load — converts through the `torogao-alsp-map/1`
//! table and the reference post-chain (optional
//! Savitzky–Golay, resample, optional Kalman, optional
//! spec-derived blink overlay, clip) into the same
//! 60 Hz track shape. The build record lives in
//! `~/workspace/gumroad-extraction-decisions-20261209/`.

#![forbid(unsafe_code)]

pub mod alsp;
pub mod alsp_blink;
pub mod alsp_map;
pub mod bake;
pub mod cue;
pub mod error;
pub mod map;
pub mod pyoko;
pub mod pyoko_map;

pub use alsp::{
    AlspConvertReport, AlspConverted, AlspOptions, AlspRaw, BlinkOverlay, convert_alsp, parse_raw,
};
pub use alsp_map::AlspMap;
pub use bake::{BakeReport, BakedTrack, bake};
pub use cue::{Cue, Shape, parse_cues_json, parse_cues_tsv};
pub use error::{VisemeError, VisemeResult};
pub use map::VisemeMap;
pub use pyoko::{ConvertReport, ConvertedTrack, IrDocument, convert, parse_ir};
pub use pyoko_map::PyokoMap;

/// This converter's id, as named in baked tracks'
/// provenance (the named-converter contract: a conversion
/// is owned by a versioned name).
pub const CONVERTER_ID: &str = "torogao-viseme/1";

/// The converter's version of record, carried into baked
/// tracks' provenance beside `CONVERTER_ID`. This
/// versions the converter contract, not either host
/// crate's release: until the 2026-12-01 lift the bake
/// emitted this crate's workspace version, which drifted
/// on workspace bumps alone (0.5.0 → 0.5.3 with no
/// bake-law change). The pin fixes it at the value the
/// shipped bake emitted at the lift (0.5.3), so the lift
/// changes no byte of any baked track; from here it is
/// bumped only with a bake-law change — deliberately, in
/// this crate and in `lumen-viseme` in the same act.
pub const CONVERTER_VERSION: &str = "0.5.3";

/// The pyoko converter's id, recorded in the provenance
/// of every track it converts (the same named-converter
/// contract as `CONVERTER_ID`). The `/1` is the
/// conversion law's version: the IR reading, the linear
/// reconstruction, and the sampling law in `pyoko`.
pub const PYOKO_CONVERTER_ID: &str = "torogao-pyoko/1";

/// The pyoko converter's version of record, carried
/// into converted tracks' provenance beside
/// `PYOKO_CONVERTER_ID`; bumped only with a
/// conversion-law change, deliberately.
pub const PYOKO_CONVERTER_VERSION: &str = "1.0.0";

/// The ALSP converter's id, recorded in the provenance
/// of every track it converts (the same named-converter
/// contract as `CONVERTER_ID`). The `/1` is the
/// conversion law's version: the raw-document reading,
/// the post-chain, and the sampling law in `alsp`.
pub const ALSP_CONVERTER_ID: &str = "torogao-alsp/1";

/// The ALSP converter's version of record, carried
/// into converted tracks' provenance beside
/// `ALSP_CONVERTER_ID`; bumped only with a
/// conversion-law change, deliberately.
pub const ALSP_CONVERTER_VERSION: &str = "1.0.0";

/// Hex SHA-256 of a byte string — the form provenance
/// records carry (`source_sha256`).
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn sha256_hex_matches_the_empty_input_vector() {
        assert_eq!(
            super::sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
