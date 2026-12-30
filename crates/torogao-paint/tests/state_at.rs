// SPDX-License-Identifier: BSD-2-Clause
// Copyright (c) 2026, Nice Thoughts Ranch

//! Gates for `Document::state_at` (the Paints-UNDO native
//! slice, 2026-12-29): the replay compiler's scrub
//! operation over the existing op log.
//!
//! Validation half: for every index `k` of a scripted
//! multi-op fixture, `state_at(k)` equals the state the
//! incremental control produced by applying the first
//! `k` ops one at a time (the control is the falsifier —
//! replay must match live authoring exactly, the gate
//! an inferred process cannot pass). Twin runs of the
//! whole fixture produce byte-identical PNG exports at
//! every index.
//!
//! Adversarial half: index 0, the final index, indices
//! past the end of the log (refused by name, source
//! untouched), a log with an undo walk (redo tail
//! present — `state_at` addresses the full log, not the
//! cursor), and independence of the returned document
//! from its source.

use torogao_paint::document::Document;
use torogao_paint::error::PaintError;
use torogao_paint::hash::{sha256_bytes, to_hex};
use torogao_paint::layer::LayerId;
use torogao_paint::ops::{LayerPropsChange, Op, Rect};
use torogao_paint::stroke::StampMode;
use torogao_paint::{StrokeParams, StrokeSample, build_stamp_run};

const W: u32 = 96;
const H: u32 = 64;

fn stroke(samples: &[(f64, f64, f64)], diameter: u32) -> Vec<torogao_paint::Stamp> {
    let held: Vec<StrokeSample> = samples
        .iter()
        .map(|(x, y, p)| StrokeSample {
            x_px: *x,
            y_px: *y,
            pressure: *p,
        })
        .collect();
    let params = StrokeParams {
        diameter_px: diameter,
        ..StrokeParams::default()
    };
    build_stamp_run(&held, &params).expect("stamp run")
}

/// The scripted fixture: layer structure, fills, strokes,
/// property changes, a reorder, and a removal — nine ops
/// touching every state component `state_at` must carry.
fn fixture_ops() -> Vec<Op> {
    let paper = LayerId(1);
    let ink = LayerId(2);
    let wash = LayerId(3);
    vec![
        Op::LayerAdd {
            id: paper,
            name: "paper".to_string(),
            after: None,
        },
        Op::FillRect {
            layer: paper,
            rect: Rect {
                x: 0,
                y: 0,
                width: W,
                height: H,
            },
            color: [238, 234, 224, 255],
        },
        Op::LayerAdd {
            id: ink,
            name: "ink".to_string(),
            after: Some(paper),
        },
        Op::StampRun {
            layer: ink,
            mode: StampMode::Paint,
            color: [30, 28, 60, 255],
            opacity: 255,
            flow: 200,
            stamps: stroke(
                &[(10.0, 32.0, 0.4), (48.0, 20.0, 0.9), (86.0, 40.0, 0.5)],
                12,
            ),
        },
        Op::LayerProps {
            id: ink,
            change: LayerPropsChange {
                opacity: Some(180),
                ..LayerPropsChange::default()
            },
        },
        Op::LayerAdd {
            id: wash,
            name: "wash".to_string(),
            after: Some(ink),
        },
        Op::StampRun {
            layer: wash,
            mode: StampMode::Paint,
            color: [200, 120, 60, 255],
            opacity: 160,
            flow: 255,
            stamps: stroke(&[(20.0, 14.0, 1.0), (76.0, 50.0, 1.0)], 24),
        },
        Op::LayerReorder {
            id: wash,
            to_index: 0,
        },
        Op::LayerRemove { id: wash },
    ]
}

/// A full state fingerprint: composite hash, effective
/// base hash, cursor, and per-layer identity, properties,
/// and a hash of every pixel — so equality means the
/// states agree on structure and raster, not just
/// appearance. Log *length* is deliberately excluded:
/// undo keeps the redo tail in the log, so two documents
/// in the same state can carry different log lengths
/// (log-prefix equality is asserted separately, against
/// the source log, in the exactness gate).
fn fingerprint(doc: &Document) -> String {
    let mut parts = vec![
        format!("composite={}", to_hex(&doc.composite_hash())),
        format!(
            "base={}",
            doc.effective_base()
                .sha256()
                .map(|hash| to_hex(&hash))
                .unwrap_or_else(|| "empty".to_string())
        ),
        format!("next={}", doc.next_layer_id().0),
        format!("cursor={}", doc.cursor()),
    ];
    for layer in doc.layers() {
        let mut pixels = Vec::with_capacity((W * H * 4) as usize);
        for y in 0..H {
            for x in 0..W {
                pixels.extend_from_slice(&layer.pixel(x, y));
            }
        }
        parts.push(format!(
            "layer {} name={:?} opacity={} blend={:?} visible={} lock={} tiles={} px={}",
            layer.id.0,
            layer.name,
            layer.opacity,
            layer.blend,
            layer.visible,
            layer.lock_alpha,
            layer.tile_count(),
            to_hex(&sha256_bytes(&pixels)),
        ));
    }
    parts.join("\n")
}

/// The incremental control: apply the fixture one op at
/// a time, fingerprinting after each prefix (index 0 is
/// the freshly built document).
fn control_fingerprints() -> (Document, Vec<String>) {
    let mut doc = Document::new_empty(W, H).expect("new document");
    let mut prints = vec![fingerprint(&doc)];
    for op in fixture_ops() {
        doc.apply_op(op).expect("fixture op applies");
        prints.push(fingerprint(&doc));
    }
    (doc, prints)
}

// --- validation half ---

#[test]
fn state_at_matches_incremental_control_at_every_index() {
    let (doc, prints) = control_fingerprints();
    assert_eq!(prints.len(), fixture_ops().len() + 1);
    for (k, expected) in prints.iter().enumerate() {
        let replayed = doc.state_at(k).expect("state_at in range");
        assert_eq!(&fingerprint(&replayed), expected, "state_at({k}) diverged");
        assert_eq!(replayed.ops(), &doc.ops()[..k], "state_at({k}) log prefix");
    }
}

#[test]
fn state_at_final_index_equals_live_document() {
    let (doc, _) = control_fingerprints();
    let replayed = doc
        .state_at(doc.ops().len())
        .expect("state_at at final index");
    assert_eq!(fingerprint(&replayed), fingerprint(&doc));
}

#[test]
fn twin_runs_are_byte_identical_at_every_index() {
    let (first, _) = control_fingerprints();
    let (second, _) = control_fingerprints();
    for k in 0..=first.ops().len() {
        let a = first
            .state_at(k)
            .expect("first run")
            .export_png()
            .expect("png a");
        let b = second
            .state_at(k)
            .expect("second run")
            .export_png()
            .expect("png b");
        assert_eq!(a, b, "twin runs diverged at index {k}");
        // And a repeated call on the same document agrees.
        let again = first
            .state_at(k)
            .expect("repeat")
            .export_png()
            .expect("png c");
        assert_eq!(a, again, "repeated state_at({k}) diverged");
    }
}

// --- adversarial half ---

#[test]
fn state_at_zero_is_the_blank_document() {
    let (doc, _) = control_fingerprints();
    let blank = doc.state_at(0).expect("state_at(0)");
    assert!(blank.layers().is_empty());
    assert_eq!(blank.cursor(), 0);
    assert!(blank.ops().is_empty());
    assert_eq!(blank.composite(), vec![0u8; (W * H * 4) as usize]);
}

#[test]
fn out_of_range_index_is_refused_by_name_and_source_is_untouched() {
    let (doc, _) = control_fingerprints();
    let before = fingerprint(&doc);
    let len = doc.ops().len();
    for bad in [len + 1, usize::MAX] {
        match doc.state_at(bad) {
            Err(PaintError::Limit { what, value, limit }) => {
                assert_eq!(what, "op index");
                assert_eq!(value, bad as u64);
                assert_eq!(limit, len as u64);
            }
            Ok(_) => panic!("state_at({bad}) must refuse by name, got Ok"),
            Err(other) => panic!("state_at({bad}) must refuse by name, got {other:?}"),
        }
    }
    assert_eq!(fingerprint(&doc), before, "refusals mutated the source");
}

#[test]
fn state_at_addresses_the_full_log_past_an_undo_cursor() {
    let (mut doc, prints) = control_fingerprints();
    let len = doc.ops().len();
    // Walk the log back twice: the cursor retreats, the
    // redo tail survives, and the live state is prints[len-2].
    assert!(doc.undo());
    assert!(doc.undo());
    assert_eq!(doc.cursor(), len - 2);
    assert_eq!(fingerprint(&doc), prints[len - 2]);
    // state_at ignores the cursor: the final state is
    // still reachable, and every prefix still matches.
    for (k, expected) in prints.iter().enumerate() {
        let replayed = doc.state_at(k).expect("state_at over redo tail");
        assert_eq!(
            &fingerprint(&replayed),
            expected,
            "state_at({k}) after undo"
        );
    }
    // The scrub did not move the source cursor or state.
    assert_eq!(doc.cursor(), len - 2);
    assert_eq!(fingerprint(&doc), prints[len - 2]);
}

#[test]
fn returned_document_is_independent_of_its_source() {
    let (doc, prints) = control_fingerprints();
    let len = doc.ops().len();
    let mut mid = doc.state_at(4).expect("state_at mid-log");
    assert_eq!(fingerprint(&mid), prints[4]);
    // The returned document is a real document: it undoes
    // along its own prefix and accepts new ops, none of
    // which reach back into the source.
    assert!(mid.undo());
    assert_eq!(fingerprint(&mid), prints[3]);
    mid.add_layer("scratch".to_string()).expect("extend copy");
    assert_eq!(
        fingerprint(&doc),
        prints[len],
        "source changed via its copy"
    );
    assert_eq!(doc.ops().len(), len);
}
