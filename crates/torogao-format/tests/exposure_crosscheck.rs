//! The Item 1 exposure cross-check (OpenToonz adaptation):
//! a fifteen-fixture corpus of clip documents, run through
//! this crate's exposure reader, with every outcome pinned
//! in the corpus manifest — a resolved fixture pins the
//! SHA-256 of its resolved output text, a refusal fixture
//! pins its `TG-CLIP-EXPOSURE-*` code.
//!
//! The same corpus runs through the lumen sibling's engine
//! in its own harness; the two implementations were written
//! separately against the format's semantics, so agreement
//! across the corpus is evidence about the semantics, not
//! about a shared code path. The corpus and its manifest
//! live in `tests/exposure_corpus/` beside this file.
//!
//! Setting `EXPOSURE_CORPUS_DUMP_DIR` writes each fixture's
//! output text (or `REFUSAL <code>`) into that directory
//! instead of comparing against the manifest — the mode the
//! cross-side mechanical diff runs in before pinning.
//! `EXPOSURE_CORPUS_DIR` overrides the corpus location (the
//! planted-control runs point it at mutated copies).

use sha2::{Digest, Sha256};
use torogao_format::motion_clip_exposure::{effective_frame, resolve, tracks_from_document};

fn corpus_dir() -> String {
    match std::env::var("EXPOSURE_CORPUS_DIR") {
        Ok(dir) => dir,
        Err(_) => format!("{}/tests/exposure_corpus", env!("CARGO_MANIFEST_DIR")),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn read_text(path: &str) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|error| panic!("read {path}: {error}"))
}

/// The frames a fixture is probed at, computed from the
/// document alone: the clip range padded by two frames on
/// each side, and — for a looping clip — two full loop
/// periods past the loop's end, plus two. Sorted, deduped.
fn probe_frames(range: (i64, i64), loop_range: Option<(i64, i64)>) -> Vec<i64> {
    let mut frames: Vec<i64> = (range.0 - 2..=range.1 + 2).collect();
    if let Some((loop_start, loop_end)) = loop_range {
        let period = loop_end - loop_start;
        frames.extend(loop_end + 1..=loop_end + 2 * period + 2);
    }
    frames.sort_unstable();
    frames.dedup();
    frames
}

fn range_of(doc: &serde_json::Value) -> (i64, i64) {
    (
        doc["range"]["start"]
            .as_i64()
            .expect("range.start is an integer"),
        doc["range"]["end"]
            .as_i64()
            .expect("range.end is an integer"),
    )
}

fn loop_of(doc: &serde_json::Value) -> Option<(i64, i64)> {
    let loop_value = &doc["loop"];
    if loop_value.is_null() {
        return None;
    }
    Some((
        loop_value["start"]
            .as_i64()
            .expect("loop.start is an integer"),
        loop_value["end"].as_i64().expect("loop.end is an integer"),
    ))
}

/// This side's outcome for one fixture: the resolved output
/// text (one line per probe frame: the frame, then
/// ` <column>=<asset>` per track in document order), or the
/// refusal code the reader raised.
fn outcome(doc: &serde_json::Value) -> Result<String, String> {
    let range = range_of(doc);
    let loop_range = loop_of(doc);
    let tracks = tracks_from_document(doc, range).map_err(|error| error.code().to_string())?;
    let mut text = String::new();
    for frame in probe_frames(range, loop_range) {
        text.push_str(&frame.to_string());
        let landed = effective_frame(range, loop_range, frame);
        for track in &tracks {
            let asset = resolve(track, landed)
                .expect("a censused track covers every frame of the clip range");
            text.push_str(&format!(" {}={}", track.column, asset));
        }
        text.push('\n');
    }
    Ok(text)
}

#[test]
fn corpus_outcomes_match_the_manifest() {
    let dir = corpus_dir();
    let manifest: serde_json::Value =
        serde_json::from_str(&read_text(&format!("{dir}/manifest.json")))
            .expect("the corpus manifest parses");
    let fixtures = manifest["fixtures"]
        .as_array()
        .expect("manifest lists fixtures");
    assert_eq!(fixtures.len(), 15, "the corpus is fifteen fixtures");

    let dump_dir = std::env::var("EXPOSURE_CORPUS_DUMP_DIR").ok();
    if let Some(dump) = &dump_dir {
        std::fs::create_dir_all(dump).expect("the dump directory is creatable");
    }

    for fixture in fixtures {
        let file = fixture["file"].as_str().expect("fixture names its file");
        let bytes = std::fs::read(format!("{dir}/{file}"))
            .unwrap_or_else(|error| panic!("read {file}: {error}"));
        assert_eq!(
            sha256_hex(&bytes),
            fixture["sha256"].as_str().expect("fixture pins its hash"),
            "{file}: the fixture bytes match the manifest's pinned hash"
        );
        let doc: serde_json::Value =
            serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("{file} parses: {error}"));
        let result = outcome(&doc);

        if let Some(dump) = &dump_dir {
            let stem = file.strip_suffix(".json").unwrap_or(file);
            let body = match &result {
                Ok(text) => text.clone(),
                Err(code) => format!("REFUSAL {code}\n"),
            };
            std::fs::write(format!("{dump}/{stem}.out.txt"), body)
                .unwrap_or_else(|error| panic!("write dump for {file}: {error}"));
            continue;
        }

        let expect = &fixture["expect"];
        match expect["kind"].as_str().expect("expectation names its kind") {
            "resolved" => {
                let text = result.unwrap_or_else(|code| {
                    panic!("{file}: expected a resolution, got refusal {code}")
                });
                assert_eq!(
                    sha256_hex(text.as_bytes()),
                    expect["output_sha256"]
                        .as_str()
                        .expect("resolved pins its output hash"),
                    "{file}: the resolved output matches the pinned hash"
                );
            }
            "refusal" => {
                let code = result
                    .err()
                    .unwrap_or_else(|| panic!("{file}: expected a refusal, got a resolution"));
                assert_eq!(
                    code,
                    expect["code"].as_str().expect("refusal pins its code"),
                    "{file}: the refusal code matches the pinned code"
                );
            }
            other => panic!("{file}: unknown expectation kind {other}"),
        }
    }
}
