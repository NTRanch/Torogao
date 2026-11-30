//! Rung H6 gates for `torogao-motion-clip/2` (2026-11-29):
//! Naga validation in the validator path, and the SPIR-V
//! hash in the freeze block. The proof artefact is the
//! `golden-shader` golden — fixture class, as FORMATS.md
//! records: a PASS here proves the mechanism (the Naga gate
//! and the freeze hash), not a production shader clip. A
//! production proof still needs a shader clip authored
//! against a real rig.
//!
//! Gate map (H6 design of record,
//! small-instruments-20261129/build2-h6-shader/RECORD.md):
//! G1 the planted-bad control refuses `TG-CLIP-SHADER-NAGA`
//! (also in the golden suite's malformed table); G2 the
//! golden validates with Naga in the path; G3 a fresh freeze
//! carries `shader_spirv` for `hair_flutter` while the freeze
//! hash itself is unchanged; G4 twin freezes are
//! byte-identical; G5 re-validation from the frozen form
//! refuses tampering with `TG-CLIP-FREEZE-SPIRV-MISMATCH`;
//! G6 lives in the golden suite (all five goldens still
//! reproduce their recorded hashes and documents).

use torogao_format::jsonfmt::to_d_json;
use torogao_format::motion_clip::{
    freeze_document, freeze_hash, shader_spirv_sha256, validate_clip, validate_document,
};

/// The compiler stamp the goldens were frozen with.
const GOLDEN_COMPILER: &str = "torogao-format motion_clip h0 (2026-11-27)";
/// The band class the goldens were frozen under.
const GOLDEN_BAND: &str = "tier2-1e-6";
/// The shader golden's recorded freeze hash (pre-H6 and
/// post-H6 alike: the hash does not cover the freeze block).
const SHADER_FREEZE_SHA256: &str =
    "c56665d1db41173391277ee0bbbe6e11d8c514bd83c8eec4b95607c4b3832272";

fn golden_dir() -> String {
    format!("{}/tests/golden/motion-clip-2", env!("CARGO_MANIFEST_DIR"))
}

fn read_text(path: &str) -> String {
    let bytes = std::fs::read(path).unwrap_or_else(|error| panic!("read {path}: {error}"));
    String::from_utf8(bytes).unwrap_or_else(|error| panic!("utf8 {path}: {error}"))
}

fn trimmed(text: &str) -> &str {
    text.strip_suffix('\n').unwrap_or(text)
}

fn shader_source_doc() -> serde_json::Value {
    let text = read_text(&format!("{}/shader.source.json", golden_dir()));
    serde_json::from_str(trimmed(&text)).expect("the shader source golden parses")
}

fn shader_clip_doc() -> serde_json::Value {
    let text = read_text(&format!("{}/shader.clip.json", golden_dir()));
    serde_json::from_str(trimmed(&text)).expect("the shader clip golden parses")
}

#[test]
fn g1_the_planted_bad_shader_refuses_with_the_naga_code() {
    // The malformed fixture declares every uniform in its
    // contract and passes the textual scan; only the function
    // body's identifier is wrong, so only Naga can refuse it.
    let path = format!("{}/malformed/naga-invalid.json", golden_dir());
    let bytes = std::fs::read(&path).expect("the fixture reads");
    let refused = validate_clip(&bytes);
    assert_eq!(
        refused
            .expect_err("the planted-bad shader must refuse")
            .code(),
        "TG-CLIP-SHADER-NAGA"
    );
}

#[test]
fn g2_the_golden_shader_validates_with_naga_in_the_path() {
    let doc = shader_source_doc();
    let source = doc["shaders"][0]["source"]
        .as_str()
        .expect("the golden carries WGSL source");
    let hash = shader_spirv_sha256(source).expect("Naga validates and emits SPIR-V");
    assert_eq!(hash.len(), 64);
    // The SPIR-V hash is deterministic for a fixed source.
    assert_eq!(shader_spirv_sha256(source).expect("emits again"), hash);
}

#[test]
fn g3_a_fresh_freeze_carries_spirv_and_the_recorded_freeze_hash() {
    let frozen = freeze_document(&shader_source_doc(), GOLDEN_COMPILER, GOLDEN_BAND)
        .expect("the shader golden freezes");
    assert_eq!(
        frozen["freeze"]["sha256"].as_str().expect("freeze hash"),
        SHADER_FREEZE_SHA256,
        "the freeze hash is unchanged by the additive field"
    );
    let entries = frozen["freeze"]["shader_spirv"]
        .as_array()
        .expect("the freeze carries the SPIR-V list");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["module"], "hair_flutter");
    let hash = entries[0]["sha256"].as_str().expect("SPIR-V hash");
    assert_eq!(hash.len(), 64);
    assert!(
        hash.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "the SPIR-V hash is lowercase hex"
    );
    // The committed golden is exactly this frozen document.
    let committed = read_text(&format!("{}/shader.clip.json", golden_dir()));
    assert_eq!(to_d_json(&frozen), trimmed(&committed));
}

#[test]
fn g4_twin_freezes_are_byte_identical() {
    let first =
        freeze_document(&shader_source_doc(), GOLDEN_COMPILER, GOLDEN_BAND).expect("first freeze");
    let second =
        freeze_document(&shader_source_doc(), GOLDEN_COMPILER, GOLDEN_BAND).expect("second freeze");
    assert_eq!(to_d_json(&first), to_d_json(&second));
}

#[test]
fn g5_the_frozen_form_revalidates_and_tampering_refuses() {
    let frozen = shader_clip_doc();
    validate_document(&frozen).expect("the committed frozen golden validates");

    // Tamper with the recorded SPIR-V hash only.
    let mut tampered = frozen.clone();
    tampered["freeze"]["shader_spirv"][0]["sha256"] = serde_json::json!("0".repeat(64));
    assert_eq!(
        validate_document(&tampered)
            .expect_err("a tampered SPIR-V hash must refuse")
            .code(),
        "TG-CLIP-FREEZE-SPIRV-MISMATCH"
    );

    // Tamper with one WGSL character and repair the freeze
    // hash, so only the SPIR-V check can catch it: the tick
    // period 48u becomes 49u — valid WGSL, different SPIR-V.
    let mut tampered = frozen;
    let source = tampered["shaders"][0]["source"]
        .as_str()
        .expect("WGSL source")
        .replace("tick % 48u", "tick % 49u");
    tampered["shaders"][0]["source"] = serde_json::json!(source);
    let repaired = freeze_hash(&tampered);
    tampered["freeze"]["sha256"] = serde_json::json!(repaired);
    assert_eq!(
        validate_document(&tampered)
            .expect_err("a tampered WGSL source must refuse")
            .code(),
        "TG-CLIP-FREEZE-SPIRV-MISMATCH"
    );
}

#[test]
fn legacy_freezes_without_spirv_still_validate() {
    // The pre-H6 committed form of this same golden carried
    // no shader_spirv field; that shape stays readable.
    let mut legacy = shader_clip_doc();
    legacy["freeze"]
        .as_object_mut()
        .expect("the freeze block is an object")
        .remove("shader_spirv");
    let report = validate_document(&legacy).expect("the legacy freeze validates");
    assert_eq!(report.freeze_sha256.as_deref(), Some(SHADER_FREEZE_SHA256));
}

#[test]
fn shader_less_freezes_carry_no_spirv_field() {
    for stem in ["minimal", "loop-hold", "fac", "pose"] {
        let text = read_text(&format!("{}/{stem}.source.json", golden_dir()));
        let source: serde_json::Value =
            serde_json::from_str(trimmed(&text)).expect("the source golden parses");
        let frozen =
            freeze_document(&source, GOLDEN_COMPILER, GOLDEN_BAND).expect("the golden freezes");
        assert!(
            frozen["freeze"].get("shader_spirv").is_none(),
            "golden {stem}: a shader-less freeze carries no SPIR-V field"
        );
    }
}
