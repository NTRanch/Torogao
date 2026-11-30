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
//! pose) were pinned as REFUSED with `TG-CLIP-EVAL-NOT-JSON`
//! at the port: the viewer reader's `loop` field was not
//! optional, so it could not evaluate a non-looping frozen
//! clip, against the format specification (FORMATS.md:
//! "`loop`: `null`, or `{start, end}`") and the validator.
//! The Owner's ruling of 2026-11-30 closed that divergence
//! — the evaluator now accepts a null or absent `loop` as
//! play-once, clamp-and-hold — and this file changed
//! deliberately, in the open, as the pin always said it
//! would: `minimal` evaluates and is pinned by digest
//! below (agreed by the viewer reader carrying the same
//! minimal `Option` loop change, 2026-11-30). `fac` and
//! `pose` then refused one check later, with
//! `TG-CLIP-EVAL-TARGET-KIND`: their `morph` channels
//! were a second, older limitation of the viewer reader
//! (its target kinds were joint and parameter only) that
//! the loop refusal had masked. That refusal was pinned
//! as its own, and the Owner's morph ruling later the
//! same day (2026-11-30) changed it deliberately, in the
//! open, exactly as the pin said it would: the evaluator
//! accepts `morph` as the third target kind, and `fac`
//! and `pose` are pinned by digest below (agreed by the
//! viewer reader carrying the same minimal morph
//! change).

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
        "e28085b6f10c3024adaa43768016f2924a20a39e2b37ce62b0522abf59a5da62"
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
fn golden_minimal_samples_match_the_reference_reader() {
    // The null-loop golden whose channels are joint-only:
    // refused at the port, evaluable since the 2026-11-30
    // ruling. The digest was computed by the viewer reader
    // with the same minimal `Option` loop change, so two
    // implementations agree on it.
    let bytes = read(&format!("{}/minimal.clip.json", golden_dir()));
    assert_eq!(
        sample_digest(&bytes),
        "97b06a8d83d0631101374788125cb3af50e955f80be07962a9216a18935b7b16"
    );
}

#[test]
fn golden_fac_samples_match_the_reference_reader() {
    // The morph golden: refused at the port (loop), then
    // refused on target kind, evaluable since the Owner's
    // morph ruling (2026-11-30). The digest was computed
    // by the viewer reader with the same minimal morph
    // change, so two implementations agree on it.
    let bytes = read(&format!("{}/fac.clip.json", golden_dir()));
    assert_eq!(
        sample_digest(&bytes),
        "fc86702adc2e31dff9f4a6b29b32da3cb0c77b6076da61063affe1cd0c523c2a"
    );
}

/// Selection digest spec (shared with the `motion-clip-eval`
/// tool): SHA-256 over frames in ascending order; per frame,
/// per part-set channel in file order, the bytes of
/// `{collection}={set}` plus a newline.
fn selection_digest(bytes: &[u8]) -> String {
    let clip = parse_clip2(bytes).expect("golden parses");
    let mut hasher = Sha256::new();
    for frame in clip.range.start..=clip.range.end {
        for (collection, set) in clip.part_set_selections(frame as f64) {
            hasher.update(format!("{collection}={set}\n").as_bytes());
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
fn golden_partset_samples_and_selections_are_pinned() {
    // The part-set golden (Decision 23, 2026-11-30): one
    // joint channel plus one part-set channel stepping
    // face02 -> face01 -> face02 (the settle pattern and
    // the step back). No second reader knows the kind —
    // readers that do not refuse it whole (the format's
    // standing unknown-kind behaviour) — so the pins are
    // against the spec's stated sampling rules, computed
    // by this evaluator; the cross-implementation
    // agreement gate is the rig-side bridge regression
    // (torogao-rig's part_set_bridge test), where the same
    // selections drive the same visibility as the
    // parameter encoding they replace.
    let bytes = read(&format!("{}/partset.clip.json", golden_dir()));
    assert_eq!(
        sample_digest(&bytes),
        "538e0af4d1a74a75010a521f04b75f74c0757f32298f41809a95cb8279bd1c80"
    );
    assert_eq!(
        selection_digest(&bytes),
        "471453b1a4fc8c0e1b4f6085538c9d6ffc5e92919b99c2f6376cc027ade89716"
    );
    let clip = parse_clip2(&bytes).expect("golden parses");
    assert_eq!(clip.part_set_selections(0.0), vec![("face", "face02")]);
    assert_eq!(clip.part_set_selections(44.0), vec![("face", "face02")]);
    assert_eq!(clip.part_set_selections(45.0), vec![("face", "face01")]);
    assert_eq!(clip.part_set_selections(89.0), vec![("face", "face01")]);
    assert_eq!(clip.part_set_selections(90.0), vec![("face", "face02")]);
}

#[test]
fn golden_pose_samples_match_the_reference_reader() {
    // Same closure as fac: pose's morph channel
    // (Fac_EyeOpen weight, step) evaluates since the
    // 2026-11-30 morph ruling; the digest was agreed by
    // the viewer reader carrying the same minimal morph
    // change.
    let bytes = read(&format!("{}/pose.clip.json", golden_dir()));
    assert_eq!(
        sample_digest(&bytes),
        "03c55d3adecc5d67bd899c6d7762c0b835a6e773e1bc8124a740ca8149708771"
    );
}
