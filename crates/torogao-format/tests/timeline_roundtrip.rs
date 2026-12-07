//! Round-trip gates for the `torogao-timeline/1` prototype
//! (adapted from TiMo, arXiv:2612.06805) over the committed
//! motion-clip/2 goldens.
//!
//! The gate is the round-trip itself, in both directions:
//! clip -> timeline -> clip must reproduce the canonical bytes
//! exactly (freeze digest recomputed, never carried), and
//! timeline -> clip -> timeline must be a fixed point at the
//! compiled clip. Under the segments-annotation amendment
//! (2026-12-07) the two divergences this suite originally
//! named (free-authored desc, coarser authored segmentation)
//! are closed: authored spans and descs ride the compiled
//! clip as its `segments` annotation and return verbatim.
//! Validation and adversarial tests are balanced halves, per
//! the estate test discipline: the adversarial half plants an
//! overlapping segment, a gap, an altered keyframe, and a
//! broken freeze, and requires each to be refused or named.

use serde_json::Value;
use torogao_format::jsonfmt::to_d_json;
use torogao_format::motion_clip::{canonical_bytes, freeze_hash, validate_clip, validate_document};
use torogao_format::timeline::{compile_timeline, decompose_clip, diff_timelines};

const GOLDENS: [&str; 5] = ["fac", "loop-hold", "minimal", "pose", "shader"];

fn golden_dir() -> String {
    format!("{}/tests/golden/motion-clip-2", env!("CARGO_MANIFEST_DIR"))
}

fn read_golden(name: &str) -> Value {
    let path = format!("{}/{name}.clip.json", golden_dir());
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("read {path}: {error}"));
    serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("parse {path}: {error}"))
}

/// Every key row of a timeline as one sorted set of canonical
/// row texts: the key-data census two timelines are compared
/// by when segment boundaries legitimately differ.
fn row_census(timeline: &Value) -> Vec<String> {
    let mut rows = Vec::new();
    for segment in timeline["segments"].as_array().expect("segments") {
        for row in segment["keys"].as_array().expect("keys") {
            rows.push(to_d_json(row));
        }
    }
    rows.sort();
    rows
}

#[test]
fn golden_clips_round_trip_byte_exact() {
    for name in GOLDENS {
        let clip = read_golden(name);
        let report_before = validate_document(&clip).expect("golden validates");
        let timeline = decompose_clip(&clip).unwrap_or_else(|error| {
            panic!("{name}: decompose refused: {error}");
        });
        // The decomposition is a timeline in its own standing:
        // it serialises deterministically.
        assert_eq!(
            to_d_json(&timeline),
            to_d_json(&serde_json::from_str::<Value>(&to_d_json(&timeline)).unwrap()),
            "{name}: timeline text does not survive its own reparse"
        );
        let recompiled = compile_timeline(&timeline).unwrap_or_else(|error| {
            panic!("{name}: compile refused: {error}");
        });
        assert_eq!(
            canonical_bytes(&recompiled),
            canonical_bytes(&clip),
            "{name}: round-trip canonical bytes differ"
        );
        assert_eq!(
            freeze_hash(&recompiled),
            freeze_hash(&clip),
            "{name}: round-trip freeze hash differs"
        );
        let report_after = validate_document(&recompiled).expect("recompiled validates");
        assert_eq!(
            report_before, report_after,
            "{name}: validator reports differ across the round-trip"
        );
        // The recompiled document also passes the byte-level
        // entry point, freeze block and all.
        validate_clip(to_d_json(&recompiled).as_bytes())
            .unwrap_or_else(|error| panic!("{name}: recompiled bytes refused: {error}"));
    }
}

#[test]
fn authored_timeline_compiles_and_canonicalises_to_a_fixed_point() {
    // Behaviour under the segments-annotation amendment
    // (2026-12-07): before the amendment this test asserted
    // that decomposition canonicalised an authored timeline
    // back to the key-frame union and the generated labels,
    // naming the divergences. The amendment closes those
    // divergences: the authored spans and descs ride the
    // compiled clip as its `segments` annotation, and the
    // authored timeline is now the fixed point outright.
    let clip = read_golden("fac");
    let mut authored = decompose_clip(&clip).expect("decompose");

    // Author freely: a human desc on the first segment, and a
    // coarser segmentation (segments 0 and 1 merged).
    let segments = authored["segments"].as_array_mut().expect("segments");
    assert!(segments.len() >= 3, "fac decomposes into several segments");
    segments[0]["desc"] = Value::String("authored: the face settles".to_string());
    let second = segments.remove(1);
    segments[0]["end"] = second["end"].clone();
    let mut merged_keys = segments[0]["keys"].as_array().expect("keys").clone();
    merged_keys.extend(second["keys"].as_array().expect("keys").iter().cloned());
    segments[0]["keys"] = Value::Array(merged_keys);

    let compiled = compile_timeline(&authored).expect("authored timeline compiles");
    validate_document(&compiled).expect("compiled clip validates");

    // The authored spans and descs ride the compiled clip as
    // its segments annotation, verbatim.
    let annotation = compiled
        .get("segments")
        .and_then(Value::as_array)
        .expect("the compiled clip carries the annotation");
    let authored_segments = authored["segments"].as_array().expect("segments");
    assert_eq!(annotation.len(), authored_segments.len());
    for (entry, segment) in annotation.iter().zip(authored_segments.iter()) {
        assert_eq!(entry["start"], segment["start"]);
        assert_eq!(entry["end"], segment["end"]);
        assert_eq!(entry["desc"], segment["desc"]);
    }

    // Decomposition returns the authored timeline outright:
    // no divergence is left to name, and the key data is
    // untouched.
    let returned = decompose_clip(&compiled).expect("decompose compiled");
    assert!(
        diff_timelines(&authored, &returned).is_empty(),
        "the authored timeline must return verbatim, got: {:?}",
        diff_timelines(&authored, &returned)
    );
    assert_eq!(
        row_census(&authored),
        row_census(&returned),
        "key data changed across the round-trip"
    );
    // The fixed point: compiling the returned timeline
    // reproduces the compiled clip byte for byte.
    let recompiled = compile_timeline(&returned).expect("returned timeline compiles");
    assert_eq!(canonical_bytes(&recompiled), canonical_bytes(&compiled));
    assert_eq!(freeze_hash(&recompiled), freeze_hash(&compiled));
    assert!(
        diff_timelines(
            &returned,
            &decompose_clip(&recompiled).expect("decompose again")
        )
        .is_empty(),
        "the authored timeline is not a fixed point"
    );
}

#[test]
fn overlapping_segments_refuse_by_name() {
    let clip = read_golden("loop-hold");
    let mut timeline = decompose_clip(&clip).expect("decompose");
    // Pull the second segment's start one frame earlier: it
    // now opens inside the first segment's span.
    let segments = timeline["segments"].as_array_mut().expect("segments");
    assert!(segments.len() >= 2);
    let start = segments[1]["start"].as_i64().expect("start");
    segments[1]["start"] = Value::from(start - 1);
    let error = compile_timeline(&timeline).expect_err("overlap must refuse");
    assert_eq!(error.code(), "TG-TIMELINE-SEGMENT-OVERLAP", "{error}");
}

#[test]
fn gapped_segments_refuse_by_name() {
    let clip = read_golden("loop-hold");
    let mut timeline = decompose_clip(&clip).expect("decompose");
    // Push the second segment's start one frame later: a frame
    // of the range is now covered by no segment.
    let segments = timeline["segments"].as_array_mut().expect("segments");
    let start = segments[1]["start"].as_i64().expect("start");
    segments[1]["start"] = Value::from(start + 1);
    let error = compile_timeline(&timeline).expect_err("gap must refuse");
    assert_eq!(error.code(), "TG-TIMELINE-SEGMENT-GAP", "{error}");
}

#[test]
fn altered_keyframe_is_named_in_the_decomposition_diff() {
    let clip = read_golden("fac");
    // Thaw both copies: the working rules are the comparison's
    // ground (a frozen altered copy refuses earlier — that is
    // the next test's plant).
    let mut altered = clip.clone();
    altered.as_object_mut().expect("object").remove("freeze");
    let mut pristine = clip.clone();
    pristine.as_object_mut().expect("object").remove("freeze");
    // Alter exactly one component of exactly one key value.
    let channel = &mut altered["channels"][0];
    let target_name = channel["target"]["name"].as_str().unwrap().to_string();
    let target_property = channel["target"]["property"].as_str().unwrap().to_string();
    let key = &mut channel["keys"][0];
    let frame = key["frame"].as_i64().unwrap();
    match &mut key["value"] {
        Value::Array(components) => {
            let first = components[0].as_f64().unwrap();
            components[0] = Value::from(first + 0.5);
        }
        Value::Number(number) => {
            let value = number.as_f64().unwrap();
            key["value"] = Value::from(value + 0.5);
        }
        other => panic!("unexpected key value shape: {other}"),
    }
    let timeline_pristine = decompose_clip(&pristine).expect("decompose pristine");
    let timeline_altered = decompose_clip(&altered).expect("decompose altered");
    let diff = diff_timelines(&timeline_pristine, &timeline_altered);
    assert_eq!(
        diff.len(),
        1,
        "exactly the altered key may be named, got: {diff:?}"
    );
    assert!(
        diff[0].contains(&target_name)
            && diff[0].contains(&target_property)
            && diff[0].contains(&format!("@{frame}"))
            && diff[0].contains("differs"),
        "the diff line must name channel, property, and frame: {}",
        diff[0]
    );
}

#[test]
fn altered_frozen_clip_refuses_at_the_validator() {
    let mut altered = read_golden("fac");
    match &mut altered["channels"][0]["keys"][0]["value"] {
        Value::Array(components) => components[0] = Value::from(99.0),
        Value::Number(_) => altered["channels"][0]["keys"][0]["value"] = Value::from(99.0),
        other => panic!("unexpected key value shape: {other}"),
    }
    let error = decompose_clip(&altered).expect_err("a tampered freeze must refuse");
    assert_eq!(error.code(), "TG-CLIP-FREEZE-MISMATCH", "{error}");
}

#[test]
fn invalid_key_data_surfaces_the_clip_validators_own_code() {
    let clip = read_golden("minimal");
    let mut timeline = decompose_clip(&clip).expect("decompose");
    // An interp mode the format does not know: the timeline
    // layer assembles, and the real clip validator refuses.
    timeline["segments"][0]["keys"][0]["key"]["interp"] = Value::String("bounce".to_string());
    let error = compile_timeline(&timeline).expect_err("invalid interp must refuse");
    assert_eq!(error.code(), "TG-CLIP-INTERP", "{error}");
}

#[test]
fn undeclared_target_and_out_of_span_key_refuse_by_name() {
    let clip = read_golden("loop-hold");
    let timeline = decompose_clip(&clip).expect("decompose");
    let original = timeline;

    // A key row for a channel the header never declared.
    let mut bad_target = original.clone();
    bad_target["segments"][0]["keys"][0]["target"]["name"] =
        Value::String("NoSuchJoint".to_string());
    let error = compile_timeline(&bad_target).expect_err("unknown target must refuse");
    assert_eq!(error.code(), "TG-TIMELINE-TARGET-UNKNOWN", "{error}");

    // A key row whose frame sits outside its segment's span.
    let mut bad_frame = original.clone();
    let end = bad_frame["segments"][0]["end"].as_i64().unwrap();
    bad_frame["segments"][0]["keys"][0]["key"]["frame"] = Value::from(end + 5);
    let error = compile_timeline(&bad_frame).expect_err("out-of-span key must refuse");
    assert_eq!(error.code(), "TG-TIMELINE-KEY-FRAME", "{error}");
}
