// SPDX-License-Identifier: BSD-2-Clause
// Copyright (c) 2026, Nice Thoughts Ranch

//! The §2.4 flood fill at the format boundary: a document
//! carrying a `FillRegion` op saves and loads
//! bit-identically (twin builds produce identical files),
//! and a saved document whose recorded census was tampered
//! with is refused at load — the census is verified on
//! replay, never trusted.

use std::path::PathBuf;

use torogao_paint::ops::{Op, Rect};
use torogao_paint::{Document, PaintError, load_document, save_document};

fn scratch(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("torogao-paint-fill-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The walled 16x16 document of the unit tests, filled.
fn filled_doc() -> Document {
    let mut doc = Document::new_empty(16, 16).expect("doc");
    let layer = doc.add_layer("ink".to_string()).expect("layer");
    let wall = [0, 0, 0, 255];
    for (x, y, w, h) in [(2, 2, 12, 1), (2, 13, 12, 1), (2, 3, 1, 10), (13, 3, 1, 10)] {
        doc.apply_op(Op::FillRect {
            layer,
            rect: Rect {
                x,
                y,
                width: w,
                height: h,
            },
            color: wall,
        })
        .expect("wall");
    }
    let census = doc
        .fill_region(layer, 8, 8, [200, 30, 30, 255])
        .expect("closed fill");
    assert_eq!(census.filled, 100);
    doc
}

#[test]
fn fill_region_save_load_roundtrip_is_bit_identical() {
    let dir = scratch("roundtrip");
    let mut doc = filled_doc();
    let path = dir.join("filled.tpaint");
    save_document(&mut doc, &path).expect("save");
    let loaded = load_document(&path).expect("load");
    assert_eq!(loaded.ops(), doc.ops(), "the log survives the roundtrip");
    assert_eq!(
        loaded.composite_region(0, 0, 16, 16).expect("composite"),
        doc.composite_region(0, 0, 16, 16).expect("composite"),
        "the pixels survive the roundtrip"
    );

    // Twin build: the same op sequence in a fresh document
    // saves to identical bytes.
    let mut twin = filled_doc();
    let twin_path = dir.join("filled-twin.tpaint");
    save_document(&mut twin, &twin_path).expect("twin save");
    for rel in ["header.ron", "layers.ron", "ops.ron"] {
        let a = std::fs::read(path.join(rel)).expect("read saved");
        let b = std::fs::read(twin_path.join(rel)).expect("read twin");
        assert_eq!(a, b, "twin-run save must be byte-identical in {rel}");
    }
}

#[test]
fn tampered_census_in_a_saved_document_is_refused_at_load() {
    let dir = scratch("tamper");
    let mut doc = filled_doc();
    let path = dir.join("tampered.tpaint");
    save_document(&mut doc, &path).expect("save");
    let ops_path = path.join("ops.ron");
    let text = std::fs::read_to_string(&ops_path).expect("read ops");
    assert!(
        text.contains("filled: 100"),
        "the census is in the log: {text}"
    );
    let tampered = text.replacen("filled: 100", "filled: 999", 1);
    std::fs::write(&ops_path, tampered).expect("tamper");
    let err = match load_document(&path) {
        Ok(_) => panic!("a tampered census must refuse the load"),
        Err(err) => err,
    };
    assert!(
        matches!(err, PaintError::Format { .. }),
        "expected a format refusal naming the census mismatch, got {err:?}"
    );
}
