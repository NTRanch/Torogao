//! Golden gates for the `torogao-motion-clip/2` EVALUATOR
//! (`motion_clip_eval`): the committed golden documents,
//! sampled at every integer frame of their range, must
//! reproduce the sample digests of the evaluator of record
//! this module ports (the trial viewer's `clip2.rs`, canon
//! pin `a4581613`; digests computed with that module
//! verbatim in a reference harness, 2026-11-29).
//!
//! Digest spec (shared with the `motion-clip-eval` tool):
//! SHA-256 over frames in ascending order; per frame, per
//! channel in file order, per value component, the
//! component quantized as `(v * 1e6).round() as i64` in
//! little-endian bytes.
//!
//! The three goldens whose `loop` is `null` (fac, minimal,
//! pose) are pinned as REFUSED with `TG-CLIP-EVAL-NOT-JSON`.
//! That is the ported evaluator's behaviour of record, and
//! it is a known divergence from the format specification
//! (FORMATS.md: "`loop`: `null`, or `{start, end}`") and
//! from the validator, which accepts these documents: the
//! viewer reader's `loop` field is not optional, so it
//! cannot evaluate a non-looping frozen clip. The refusal
//! is pinned here so a future ruling that closes the
//! divergence changes this test deliberately, in the open —
//! it is not silently "fixed" in the port.

use sha2::{Digest, Sha256};
use torogao_format::motion_clip_eval::parse_clip2;

fn golden_dir() -> String {
    format!("{}/tests/golden/motion-clip-2", env!("CARGO_MANIFEST_DIR"))
}

fn read(path: &str) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|error| panic!("read {path}: {error}"))
}

fn sample_digest(bytes: &[u8]) -> String {
    let clip = parse_clip2(bytes).expect("golden parses");
    let mut hasher = Sha256::new();
    for frame in clip.range.start..=clip.range.end {
        for channel in &clip.channels {
            for component in &channel.sample(frame as f64) {
                let q = (component * 1e6).round() as i64;
                hasher.update(q.to_le_bytes());
            }
        }
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

#[test]
fn golden_loop_hold_samples_match_the_evaluator_of_record() {
    let bytes = read(&format!("{}/loop-hold.clip.json", golden_dir()));
    assert_eq!(
        sample_digest(&bytes),
        "78fddd15be6faba39b6112e24b88db1dde507fd63867be26df296aeb424bc1fe"
    );
}

#[test]
fn golden_shader_samples_match_the_evaluator_of_record() {
    let bytes = read(&format!("{}/shader.clip.json", golden_dir()));
    assert_eq!(
        sample_digest(&bytes),
        "8013d27168996095c5701ed232e96fe342c3c7d36e70b422b9f8535d19fdda3d"
    );
}

#[test]
fn golden_null_loop_documents_refuse_as_the_ported_evaluator_refuses() {
    // Known divergence from FORMATS.md (see the module
    // docs): `loop: null` is spec-valid and validator-clean,
    // but the evaluator of record's reader requires a loop
    // object. Pinned, not repaired.
    for name in ["fac", "minimal", "pose"] {
        let bytes = read(&format!("{}/{name}.clip.json", golden_dir()));
        let err = parse_clip2(&bytes).expect_err("null-loop golden refuses");
        assert_eq!(err.code(), "TG-CLIP-EVAL-NOT-JSON", "{name}");
    }
}
