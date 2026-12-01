// SPDX-License-Identifier: BSD-2-Clause
// Copyright (c) 2026, Nice Thoughts Ranch

//! Gates for the shared-style adapter (OpenToonz
//! adaptation SS2.9, Item 9): palettes referencing shared
//! style ids, resolved through a `lumen-style-table/1`
//! table. Every gate carries its positive control: the
//! planted unknown id, the planted texture-backed swatch.

use torogao_paint::palette::{Palette, Swatch};
use torogao_paint::shared_style::{ResolvedShared, SharedStyleTable, color_to_swatch_rgb};

const STUDIO: &str = r#"{
    "format": "lumen-style-table/1",
    "name": "trial-studio",
    "scope": "studio",
    "styles": [
        {"id": "skin light", "kind": "color", "color": [0.5, 0.25, 0.0, 1.0]},
        {"id": "costume.cloth", "kind": "texture", "texture": "cloth-weave-01"},
        {"id": "grade", "kind": "color", "color": [0.5, 0.75, 1.0, 1.0], "curve": {"keys": [
            {"frame": 0, "color": [0.5, 0.75, 1.0, 1.0]},
            {"frame": 48, "color": [0.0, 0.25, 0.5, 1.0]}
        ]}}
    ]
}"#;

fn shared_palette() -> Palette {
    Palette {
        name: "heroine".to_string(),
        swatches: vec![
            Swatch {
                name: "skin light".to_string(),
                rgb: [246, 205, 178],
                shared: Some("skin light".to_string()),
            },
            Swatch {
                name: "local ink".to_string(),
                rgb: [24, 22, 28],
                shared: None,
            },
        ],
    }
}

#[test]
fn shared_swatch_resolves_through_the_table() {
    let table = SharedStyleTable::parse(STUDIO).expect("table parses");
    let palette = shared_palette();
    assert_eq!(palette.shared_ids(), vec!["skin light"]);

    let resolved = palette.resolve_shared(&table, 0).expect("resolves");
    // [0.5, 0.25, 0.0] quantised round-half-up: 0.5*255 =
    // 127.5 -> 128; 0.25*255 = 63.75 -> 64; 0.0 -> 0.
    assert_eq!(resolved.swatches[0].rgb, [128, 64, 0]);
    // The local swatch passes through untouched.
    assert_eq!(resolved.swatches[1].rgb, [24, 22, 28]);
    assert_eq!(resolved.swatches[1].shared, None);
    // The source palette is not mutated.
    assert_eq!(palette.swatches[0].rgb, [246, 205, 178]);
}

#[test]
fn animated_shared_style_resolves_at_the_frame() {
    let table = SharedStyleTable::parse(STUDIO).expect("table parses");
    // Curve keys at frames 0 and 48; frame 24 is the exact
    // midpoint [0.25, 0.5, 0.75].
    assert_eq!(
        table.resolve("grade", 24).expect("resolves"),
        ResolvedShared::Color([0.25, 0.5, 0.75, 1.0])
    );
    assert_eq!(color_to_swatch_rgb([0.25, 0.5, 0.75, 1.0]), [64, 128, 191]);
}

/// PLANTED CONTROL: a swatch referencing an id the table
/// does not carry fails the freeze check by name — never a
/// silent fallback to the cached rgb.
#[test]
fn unknown_shared_id_fails_the_freeze_check() {
    let table = SharedStyleTable::parse(STUDIO).expect("table parses");
    let mut palette = shared_palette();
    palette.swatches[0].shared = Some("skin missing".to_string());
    let err = palette.freeze_check(&table).unwrap_err();
    assert!(
        format!("{err}").contains("skin missing"),
        "error names the id: {err}"
    );
    assert!(palette.resolve_shared(&table, 0).is_err());
}

/// PLANTED CONTROL: a texture style cannot back an RGB
/// swatch.
#[test]
fn texture_style_cannot_back_a_swatch() {
    let table = SharedStyleTable::parse(STUDIO).expect("table parses");
    let mut palette = shared_palette();
    palette.swatches[0].shared = Some("costume.cloth".to_string());
    let err = palette.freeze_check(&table).unwrap_err();
    assert!(
        format!("{err}").contains("costume.cloth"),
        "error names the id: {err}"
    );
}

#[test]
fn shared_palette_ron_round_trip_keeps_the_reference() {
    let palette = shared_palette();
    let text = palette.to_ron().expect("serialize");
    assert!(
        text.contains("skin light"),
        "the id is in the record: {text}"
    );
    let back: Palette = ron::from_str(&text).expect("parse");
    assert_eq!(back, palette);
}

#[test]
fn local_only_palette_record_is_unchanged() {
    // A palette with no shared swatches serialises exactly
    // as it did before the adapter: the `shared` field is
    // omitted, so existing records are byte-stable.
    let palette = Palette::working_defaults();
    let text = palette.to_ron().expect("serialize");
    assert!(!text.contains("shared"), "no shared field leaks: {text}");
    let back: Palette = ron::from_str(&text).expect("parse");
    assert_eq!(back, palette);
}

#[test]
fn table_parser_refusals() {
    // Duplicate id.
    let dup = r#"{"format":"lumen-style-table/1","name":"x","scope":"studio","styles":[
        {"id":"a","kind":"color","color":[1.0,0.0,0.0,1.0]},
        {"id":"a","kind":"color","color":[0.0,1.0,0.0,1.0]}]}"#;
    assert!(SharedStyleTable::parse(dup).is_err());
    // Wrong stamp.
    let stamp = r#"{"format":"other/1","name":"x","scope":"studio","styles":[]}"#;
    assert!(SharedStyleTable::parse(stamp).is_err());
    // Unsorted curve keys.
    let curve = r#"{"format":"lumen-style-table/1","name":"x","scope":"scene","styles":[
        {"id":"a","kind":"color","color":[0.0,0.0,0.0,1.0],"curve":{"keys":[
            {"frame":48,"color":[0.0,0.0,0.0,1.0]},
            {"frame":0,"color":[1.0,1.0,1.0,1.0]}]}}]}"#;
    assert!(SharedStyleTable::parse(curve).is_err());
    // Unknown id resolution names the id.
    let table = SharedStyleTable::parse(STUDIO).expect("table parses");
    let err = table.resolve("nope", 0).unwrap_err();
    assert!(
        format!("{err}").contains("nope"),
        "error names the id: {err}"
    );
}
