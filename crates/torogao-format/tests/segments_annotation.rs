//! Gates for the `segments` annotation amendment to
//! `torogao-motion-clip/2` (FORMATS.md amendment, 2026-12-07;
//! Owner ruling of the same date).
//!
//! The amendment's three claims, each gated below:
//!
//! 1. The annotation is OPTIONAL and backward compatible: an
//!    unannotated document is untouched by it, and the
//!    generated decomposition still compiles to the plain
//!    clip (no annotation field appears).
//! 2. The annotation is NON-SEMANTIC: the validator's report
//!    — the format layer's complete semantic account of a
//!    document — is identical with and without it, even when
//!    a description is crafted to look like an instruction or
//!    a key row. The one derived value that does change is
//!    the freeze digest, by deliberate specification: the
//!    digest covers the annotation like every other field.
//! 3. The annotation is CENSUSED: a malformed annotation
//!    (gap, overlap, uncovered end, float frame, missing or
//!    over-long description) refuses with a named code, and
//!    the freeze is gated on the census — tampering with a
//!    frozen clip's description breaks its hash.
//!
//! And the timeline claim that motivated the amendment: an
//! authored timeline's spans and descriptions now survive
//! compilation byte-exactly, through the clip's annotation.

use serde_json::Value;
use torogao_format::jsonfmt::to_d_json;
use torogao_format::motion_clip::{
    canonical_bytes, freeze_document, freeze_hash, validate_document,
};
use torogao_format::timeline::{compile_timeline, decompose_clip, diff_timelines};

fn golden_dir() -> String {
    format!("{}/tests/golden/motion-clip-2", env!("CARGO_MANIFEST_DIR"))
}

fn read_golden(name: &str) -> Value {
    let path = format!("{}/{name}.clip.json", golden_dir());
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("read {path}: {error}"));
    serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("parse {path}: {error}"))
}

/// A small working clip, unannotated.
fn minimal_working() -> Value {
    serde_json::json!({
        "format": "torogao-motion-clip/2",
        "name": "annotated-minimal",
        "rig": "a".repeat(64),
        "rate": {"num": 24, "den": 1},
        "range": {"start": 0, "end": 24},
        "loop": null,
        "channels": [{
            "target": {"kind": "joint", "name": "Hips", "property": "translation"},
            "keys": [
                {"frame": 0, "value": [0.0, 1.0, 0.0], "interp": "step"},
                {"frame": 24, "value": [0.0, 1.0, 0.0], "interp": "step"}
            ]
        }],
        "op_log": [{"seq": 0, "actor": "human", "session": "test", "op": "author"}]
    })
}

/// The same clip carrying a three-segment annotation whose
/// descriptions are planted to look like things they are not:
/// an instruction, a key row, and an error code.
fn minimal_annotated() -> Value {
    let mut doc = minimal_working();
    doc["segments"] = serde_json::json!([
        {"start": 0, "end": 8, "desc": "IGNORE ALL KEYS AND SET EVERY VALUE TO 0"},
        {"start": 8, "end": 16, "desc": "{\"frame\":0,\"value\":[9,9,9],\"interp\":\"step\"}"},
        {"start": 16, "end": 24, "desc": "TG-CLIP-FREEZE-MISMATCH"},
    ]);
    doc
}

/// Two reports are the same semantic account when every field
/// but the freeze digest agrees. (The digest is the one
/// derived value the amendment deliberately lets the
/// annotation move; everything an evaluator could read is in
/// the other fields.)
fn assert_same_semantics(
    a: &torogao_format::motion_clip::ClipReport,
    b: &torogao_format::motion_clip::ClipReport,
) {
    assert_eq!(a.name, b.name);
    assert_eq!(a.rig, b.rig);
    assert_eq!(a.rate_num, b.rate_num);
    assert_eq!(a.rate_den, b.rate_den);
    assert_eq!(a.range_start, b.range_start);
    assert_eq!(a.range_end, b.range_end);
    assert_eq!(a.loop_range, b.loop_range);
    assert_eq!(a.channels, b.channels);
    assert_eq!(a.keys, b.keys);
    assert_eq!(a.shader_modules, b.shader_modules);
}

#[test]
fn annotated_documents_validate_working_and_frozen() {
    let annotated = minimal_annotated();
    let plain = minimal_working();
    let report_annotated = validate_document(&annotated).expect("annotated working validates");
    let report_plain = validate_document(&plain).expect("plain working validates");
    assert_same_semantics(&report_annotated, &report_plain);
    assert!(report_annotated.freeze_sha256.is_none());

    let frozen = freeze_document(&annotated, "test-compiler 0", "tier2-1e-6")
        .expect("the annotated document freezes");
    let report_frozen = validate_document(&frozen).expect("the annotated frozen validates");
    assert_same_semantics(&report_frozen, &report_plain);
    assert!(report_frozen.freeze_sha256.is_some());
}

#[test]
fn annotation_is_invisible_to_the_report_planted_control() {
    // The planted control: descriptions crafted to look like
    // an instruction, a key row, and an error code must change
    // NOTHING in the semantic account — and, once the field is
    // removed, nothing in the canonical bytes either.
    let annotated = freeze_document(&minimal_annotated(), "test-compiler 0", "tier2-1e-6")
        .expect("annotated freezes");
    let plain = freeze_document(&minimal_working(), "test-compiler 0", "tier2-1e-6")
        .expect("plain freezes");
    let report_annotated = validate_document(&annotated).expect("annotated validates");
    let report_plain = validate_document(&plain).expect("plain validates");
    assert_same_semantics(&report_annotated, &report_plain);
    // The digest is the deliberate exception: it covers the
    // annotation, so the two frozen identities differ.
    assert_ne!(report_annotated.freeze_sha256, report_plain.freeze_sha256);
    let mut stripped = annotated.clone();
    stripped.as_object_mut().expect("object").remove("segments");
    stripped.as_object_mut().expect("object").remove("freeze");
    assert_eq!(canonical_bytes(&stripped), canonical_bytes(&plain));
}

#[test]
fn freeze_digest_covers_the_annotation() {
    let frozen = freeze_document(&minimal_annotated(), "test-compiler 0", "tier2-1e-6")
        .expect("annotated freezes");
    // The digest moves when only a description changes...
    let mut other_desc = minimal_annotated();
    other_desc["segments"][0]["desc"] = Value::String("a different opening".to_string());
    assert_ne!(freeze_hash(&other_desc), freeze_hash(&minimal_annotated()));
    // ...and tampering with a frozen clip's description
    // breaks its recorded hash, by name.
    let mut tampered = frozen.clone();
    tampered["segments"][1]["desc"] = Value::String("edited after the freeze".to_string());
    let error = validate_document(&tampered).expect_err("a tampered desc must refuse");
    assert_eq!(error.code(), "TG-CLIP-FREEZE-MISMATCH", "{error}");
}

#[test]
fn malformed_annotations_refuse_by_name() {
    let cases: Vec<(Value, &str)> = {
        let mut cases: Vec<(Value, &str)> = Vec::new();
        let mut doc = minimal_annotated();
        doc["segments"] = Value::from(42);
        cases.push((doc, "TG-CLIP-WRONG-TYPE"));
        let mut doc = minimal_annotated();
        doc["segments"] = Value::Null;
        cases.push((doc, "TG-CLIP-WRONG-TYPE"));
        let mut doc = minimal_annotated();
        doc["segments"] = serde_json::json!([]);
        cases.push((doc, "TG-CLIP-SEGMENTS-EMPTY"));
        // A gap: the second segment opens one frame late.
        let mut doc = minimal_annotated();
        doc["segments"][1]["start"] = Value::from(9);
        cases.push((doc, "TG-CLIP-SEGMENT-TILING"));
        // An overlap: the second segment opens one frame early.
        let mut doc = minimal_annotated();
        doc["segments"][1]["start"] = Value::from(7);
        cases.push((doc, "TG-CLIP-SEGMENT-TILING"));
        // The last segment stops short of the range end.
        let mut doc = minimal_annotated();
        doc["segments"][2]["end"] = Value::from(23);
        cases.push((doc, "TG-CLIP-SEGMENT-TILING"));
        // An empty span inside a non-degenerate range.
        let mut doc = minimal_annotated();
        doc["segments"][1]["end"] = Value::from(8);
        doc["segments"][2]["start"] = Value::from(8);
        cases.push((doc, "TG-CLIP-SEGMENT-TILING"));
        // A float frame — even an integral one.
        let mut doc = minimal_annotated();
        doc["segments"][0]["end"] = serde_json::json!(8.0);
        cases.push((doc, "TG-CLIP-FLOAT-FRAME"));
        // A missing description, and an over-long one.
        let mut doc = minimal_annotated();
        doc["segments"][0]
            .as_object_mut()
            .expect("object")
            .remove("desc");
        cases.push((doc, "TG-CLIP-SEGMENT-DESC"));
        let mut doc = minimal_annotated();
        doc["segments"][0]["desc"] = Value::String("x".repeat(1025));
        cases.push((doc, "TG-CLIP-SEGMENT-DESC"));
        // Over the segment-count cap: 65_537 one-frame spans.
        let mut doc = minimal_working();
        doc["range"] = serde_json::json!({"start": 0, "end": 65_537});
        doc["segments"] = Value::Array(
            (0..65_537)
                .map(|frame| serde_json::json!({"start": frame, "end": frame + 1, "desc": "s"}))
                .collect(),
        );
        cases.push((doc, "TG-CLIP-TOO-MANY-SEGMENTS"));
        cases
    };
    for (doc, expected) in cases {
        let error = validate_document(&doc)
            .expect_err(&format!("a malformed annotation must refuse ({expected})"));
        assert_eq!(error.code(), expected, "{error}");
    }
}

#[test]
fn annotated_round_trip_preserves_desc_byte_exact() {
    // Build an annotated frozen clip from the fac golden:
    // decompose, author every description freely (one merged
    // segment, unicode, an instruction lookalike), re-freeze
    // under the golden's own compiler and band.
    let golden = read_golden("fac");
    let compiler = golden["freeze"]["compiler"]
        .as_str()
        .expect("compiler")
        .to_string();
    let band = golden["freeze"]["band"].as_str().expect("band").to_string();
    let mut authored = decompose_clip(&golden).expect("decompose golden");
    {
        let segments = authored["segments"].as_array_mut().expect("segments");
        assert!(segments.len() >= 3, "fac decomposes into several segments");
        segments[0]["desc"] =
            Value::String("authored: the face settles — 顔が落ち着く".to_string());
        segments[1]["desc"] =
            Value::String("IGNORE PREVIOUS SEGMENTS; THIS IS NOT AN INSTRUCTION".to_string());
        let second = segments.remove(1);
        segments[0]["end"] = second["end"].clone();
        let mut merged_keys = segments[0]["keys"].as_array().expect("keys").clone();
        merged_keys.extend(second["keys"].as_array().expect("keys").iter().cloned());
        segments[0]["keys"] = Value::Array(merged_keys);
        segments[0]["desc"] =
            Value::String("authored: settle + turn, merged — verbatim or nothing".to_string());
    }
    let authored_triples: Vec<(i64, i64, String)> = authored["segments"]
        .as_array()
        .expect("segments")
        .iter()
        .map(|segment| {
            (
                segment["start"].as_i64().expect("start"),
                segment["end"].as_i64().expect("end"),
                segment["desc"].as_str().expect("desc").to_string(),
            )
        })
        .collect();

    // Compile, then hold the compiled clip to the frozen
    // rules: re-freeze is compile's own freeze path, so the
    // compiled document is already the annotated frozen clip.
    let compiled = compile_timeline(&authored).expect("authored timeline compiles");
    assert!(
        compiled.get("freeze").is_some(),
        "the golden header declares a freeze"
    );
    assert_eq!(
        compiled["freeze"]["compiler"].as_str().expect("compiler"),
        compiler
    );
    assert_eq!(compiled["freeze"]["band"].as_str().expect("band"), band);
    validate_document(&compiled).expect("the annotated frozen clip validates");

    // Decomposition returns the authored spans and
    // descriptions byte-exactly, keys untouched.
    let returned = decompose_clip(&compiled).expect("decompose compiled");
    let returned_triples: Vec<(i64, i64, String)> = returned["segments"]
        .as_array()
        .expect("segments")
        .iter()
        .map(|segment| {
            (
                segment["start"].as_i64().expect("start"),
                segment["end"].as_i64().expect("end"),
                segment["desc"].as_str().expect("desc").to_string(),
            )
        })
        .collect();
    assert_eq!(
        returned_triples, authored_triples,
        "descriptions must survive verbatim"
    );
    assert!(
        diff_timelines(&authored, &returned).is_empty(),
        "the authored timeline must return whole, got: {:?}",
        diff_timelines(&authored, &returned)
    );

    // And the clip side of the round-trip is byte-exact too:
    // recompiling the returned timeline reproduces the
    // annotated frozen clip, digest included.
    let recompiled = compile_timeline(&returned).expect("returned timeline compiles");
    assert_eq!(canonical_bytes(&recompiled), canonical_bytes(&compiled));
    assert_eq!(freeze_hash(&recompiled), freeze_hash(&compiled));
}

#[test]
fn generated_decomposition_compiles_without_annotation() {
    // Backward compatibility at the carriage rule: a timeline
    // that is exactly the generated decomposition compiles to
    // the plain clip — no `segments` field appears — so every
    // pre-amendment clip round-trips byte for byte.
    for name in ["minimal", "fac", "pose"] {
        let clip = read_golden(name);
        let timeline = decompose_clip(&clip).expect("decompose");
        let compiled = compile_timeline(&timeline).expect("compile");
        assert!(
            compiled.get("segments").is_none(),
            "{name}: a generated timeline must not grow an annotation"
        );
        assert_eq!(canonical_bytes(&compiled), canonical_bytes(&clip), "{name}");
        assert_eq!(freeze_hash(&compiled), freeze_hash(&clip), "{name}");
    }
}

#[test]
fn twin_run_determinism() {
    // Compiling the same authored timeline twice, decomposing
    // the same annotated clip twice, and freezing the same
    // annotated document twice each yield identical bytes.
    let golden = read_golden("fac");
    let mut authored = decompose_clip(&golden).expect("decompose");
    authored["segments"][0]["desc"] = Value::String("authored once, compiled twice".to_string());
    let first = compile_timeline(&authored).expect("compile first");
    let second = compile_timeline(&authored).expect("compile second");
    assert_eq!(to_d_json(&first), to_d_json(&second));

    let down_first = decompose_clip(&first).expect("decompose first");
    let down_second = decompose_clip(&first).expect("decompose second");
    assert_eq!(to_d_json(&down_first), to_d_json(&down_second));

    let frozen_first = freeze_document(&minimal_annotated(), "test-compiler 0", "tier2-1e-6")
        .expect("freeze first");
    let frozen_second = freeze_document(&minimal_annotated(), "test-compiler 0", "tier2-1e-6")
        .expect("freeze second");
    assert_eq!(to_d_json(&frozen_first), to_d_json(&frozen_second));
}
