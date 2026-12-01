//! The exposure wiring (2026-12-01): the validator
//! (`validate_document` / `validate_clip`) and the evaluator
//! (`parse_clip2`) consume the exposure module, so a clip
//! document's `exposure` section is censused by validation
//! (and by the freeze, which validates) and carried by the
//! parsed clip. Before the wiring, the section was read
//! only by the cross-check harness calling the module
//! directly; a malformed section passed both surfaces.
//!
//! Controls: a valid section is counted by the report and
//! resolved by the evaluator (positive); planted GAP,
//! DUP-COLUMN, and float-frame SHAPE sections refuse by
//! name on both surfaces (negative); a document with no
//! section behaves exactly as before (the pre-wiring
//! shape).

use serde_json::{Value, json};
use torogao_format::motion_clip::{freeze_document, validate_clip, validate_document};
use torogao_format::motion_clip_eval::parse_clip2;

const RIG: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// A working clip document over frames 0..=24 with one
/// joint channel; the exposure section is the caller's.
fn clip_doc(exposure: Option<Value>, loop_value: Value) -> Value {
    let mut doc = json!({
        "format": "torogao-motion-clip/2",
        "name": "wiring-probe",
        "rig": RIG,
        "rate": {"num": 24, "den": 1},
        "range": {"start": 0, "end": 24},
        "loop": loop_value,
        "channels": [{
            "target": {"kind": "joint", "name": "Hips", "property": "translation"},
            "keys": [
                {"frame": 0, "interp": "step", "key_type": "keyframe", "value": [0.0, 1.0, 0.0]},
                {"frame": 24, "interp": "step", "key_type": "keyframe", "value": [0.0, 1.0, 0.0]}
            ]
        }],
        "op_log": [{"seq": 0, "actor": "agent", "session": "wiring-test", "op": "author probe"}]
    });
    if let Some(section) = exposure {
        doc.as_object_mut()
            .expect("the probe document is an object")
            .insert("exposure".to_string(), section);
    }
    doc
}

fn sound_section() -> Value {
    json!([
        {"column": "body", "cells": [
            {"asset": "a", "start": 0, "end": 9},
            {"asset": "b", "start": 10, "end": 24}
        ]},
        {"column": "fx", "cells": [
            {"asset": "x", "start": 0, "end": 24}
        ]}
    ])
}

fn bytes(doc: &Value) -> Vec<u8> {
    serde_json::to_vec(doc).expect("the probe document serializes")
}

#[test]
fn validator_counts_the_section() {
    let doc = clip_doc(Some(sound_section()), Value::Null);
    let report = validate_document(&doc).expect("a sound section validates");
    assert_eq!(report.exposure_tracks, 2);
    assert_eq!(report.exposure_cells, 3);
    let via_bytes = validate_clip(&bytes(&doc)).expect("the byte surface validates");
    assert_eq!(via_bytes, report);
}

#[test]
fn evaluator_carries_and_resolves_the_section() {
    let doc = clip_doc(Some(sound_section()), Value::Null);
    let clip = parse_clip2(&bytes(&doc)).expect("a sound section parses");
    assert_eq!(clip.exposure.len(), 2);
    assert_eq!(
        clip.exposure_selections(0.0),
        vec![("body", "a"), ("fx", "x")]
    );
    assert_eq!(
        clip.exposure_selections(9.5),
        vec![("body", "a"), ("fx", "x")],
        "a fractional playhead exposes the cell of the frame it falls in"
    );
    assert_eq!(
        clip.exposure_selections(10.0),
        vec![("body", "b"), ("fx", "x")]
    );
    assert_eq!(
        clip.exposure_selections(1000.0),
        vec![("body", "b"), ("fx", "x")],
        "no loop: the playhead clamps to the range end and holds"
    );
}

#[test]
fn evaluator_wraps_the_section_with_the_loop() {
    let doc = clip_doc(Some(sound_section()), json!({"start": 0, "end": 9}));
    let clip = parse_clip2(&bytes(&doc)).expect("a looping sound section parses");
    // Loop 0..=9 has period 9: frame 19 wraps to frame 1,
    // inside cell a — where the clamped reading (no loop)
    // lands on cell b. The wrap is the discriminator.
    assert_eq!(
        clip.exposure_selections(19.0),
        vec![("body", "a"), ("fx", "x")]
    );
    assert_eq!(
        clip.exposure_selections(19.5),
        vec![("body", "a"), ("fx", "x")]
    );
}

#[test]
fn planted_gap_refuses_by_name_on_both_surfaces() {
    let gap = json!([
        {"column": "body", "cells": [
            {"asset": "a", "start": 0, "end": 9},
            {"asset": "b", "start": 11, "end": 24}
        ]}
    ]);
    let doc = clip_doc(Some(gap), Value::Null);
    let refused = validate_document(&doc).expect_err("validation refuses a gap");
    assert_eq!(refused.code(), "TG-CLIP-EXPOSURE-GAP");
    let refused = parse_clip2(&bytes(&doc)).expect_err("the evaluator refuses a gap");
    assert_eq!(refused.code(), "TG-CLIP-EXPOSURE-GAP");
}

#[test]
fn planted_duplicate_column_refuses_by_name() {
    let dup = json!([
        {"column": "body", "cells": [{"asset": "a", "start": 0, "end": 24}]},
        {"column": "body", "cells": [{"asset": "b", "start": 0, "end": 24}]}
    ]);
    let doc = clip_doc(Some(dup), Value::Null);
    let refused = validate_document(&doc).expect_err("validation refuses a duplicate column");
    assert_eq!(refused.code(), "TG-CLIP-EXPOSURE-DUP-COLUMN");
    let refused = parse_clip2(&bytes(&doc)).expect_err("the evaluator refuses a duplicate column");
    assert_eq!(refused.code(), "TG-CLIP-EXPOSURE-DUP-COLUMN");
}

#[test]
fn planted_float_frame_refuses_by_name() {
    let float_frame = json!([
        {"column": "body", "cells": [{"asset": "a", "start": 0.5, "end": 24}]}
    ]);
    let doc = clip_doc(Some(float_frame), Value::Null);
    let refused = validate_document(&doc).expect_err("validation refuses a float frame");
    assert_eq!(refused.code(), "TG-CLIP-EXPOSURE-SHAPE");
    let refused = parse_clip2(&bytes(&doc)).expect_err("the evaluator refuses a float frame");
    assert_eq!(refused.code(), "TG-CLIP-EXPOSURE-SHAPE");
}

#[test]
fn freeze_gates_on_the_section() {
    let doc = clip_doc(Some(sound_section()), Value::Null);
    let frozen =
        freeze_document(&doc, "wiring-test", "tier2-1e-6").expect("a sound section freezes");
    let report = validate_document(&frozen).expect("the frozen document validates");
    assert_eq!(report.exposure_tracks, 2);
    assert_eq!(report.exposure_cells, 3);
    let clip = parse_clip2(&bytes(&frozen)).expect("the frozen document parses");
    assert_eq!(
        clip.exposure_selections(12.0),
        vec![("body", "b"), ("fx", "x")]
    );

    let gap = json!([
        {"column": "body", "cells": [
            {"asset": "a", "start": 0, "end": 9},
            {"asset": "b", "start": 11, "end": 24}
        ]}
    ]);
    let bad = clip_doc(Some(gap), Value::Null);
    let refused = freeze_document(&bad, "wiring-test", "tier2-1e-6")
        .expect_err("the freeze refuses a gap in the section");
    assert_eq!(refused.code(), "TG-CLIP-EXPOSURE-GAP");
}

#[test]
fn no_section_is_the_pre_wiring_shape() {
    let doc = clip_doc(None, Value::Null);
    let report = validate_document(&doc).expect("a sectionless document validates");
    assert_eq!(report.exposure_tracks, 0);
    assert_eq!(report.exposure_cells, 0);
    let clip = parse_clip2(&bytes(&doc)).expect("a sectionless document parses");
    assert!(clip.exposure.is_empty());
    assert!(clip.exposure_selections(12.0).is_empty());
}
