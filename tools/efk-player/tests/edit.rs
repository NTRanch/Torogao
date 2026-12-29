//! Stage 4 splice-edit tests: a resource-path replacement and
//! a dynamic-input default change land in the retained INFO /
//! primary BIN_ spans, read back through the parser, and leave
//! every unedited byte identical to the Stage 3 round-trip.
//! Refusals are by name.

use efk_player::{EfkEdit, apply_edits, parse, write};

fn path_entry(s: &str) -> Vec<u8> {
    let mut units: Vec<u16> = s.encode_utf16().collect();
    units.push(0);
    let mut out = Vec::new();
    out.extend_from_slice(&(units.len() as i32).to_le_bytes());
    for u in units {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

fn table(info_order: bool) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&1i32.to_le_bytes());
    out.extend_from_slice(&path_entry("Texture/Particle100.png"));
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    // Slots 3/4: INFO carries model then sound, BIN_ sound then
    // model (the E1 swap).
    let (a, b) = if info_order {
        ("Model/Skull.efkmodel", "Sound/se.wav")
    } else {
        ("Sound/se.wav", "Model/Skull.efkmodel")
    };
    out.extend_from_slice(&1i32.to_le_bytes());
    out.extend_from_slice(&path_entry(a));
    out.extend_from_slice(&1i32.to_le_bytes());
    out.extend_from_slice(&path_entry(b));
    out.extend_from_slice(&0i32.to_le_bytes());
    out
}

fn chunk(tag: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(tag);
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(body);
    out
}

fn specimen() -> Vec<u8> {
    let mut info = Vec::new();
    info.extend_from_slice(&1610i32.to_le_bytes());
    info.extend_from_slice(&table(true));
    info.extend_from_slice(&0i32.to_le_bytes()); // curves
    let mut bin = Vec::new();
    bin.extend_from_slice(b"SKFE");
    bin.extend_from_slice(&1610i32.to_le_bytes());
    bin.extend_from_slice(&table(false));
    bin.extend_from_slice(&0i32.to_le_bytes()); // curves
    bin.extend_from_slice(&2i32.to_le_bytes());
    bin.extend_from_slice(&0.5f32.to_le_bytes());
    bin.extend_from_slice(&1.0f32.to_le_bytes());
    bin.extend_from_slice(&7i32.to_le_bytes());
    bin.extend_from_slice(&[1u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
    let mut out = Vec::new();
    out.extend_from_slice(b"EFKE");
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&chunk(b"INFO", &info));
    out.extend_from_slice(&chunk(b"EDIT", &[0x78, 0x9c, 1, 2, 3]));
    out.extend_from_slice(&chunk(b"BIN_", &bin));
    out
}

#[test]
fn resource_and_dynamic_edits_read_back() {
    let bytes = specimen();
    let fx = parse(&bytes).expect("specimen parses");
    let edited = apply_edits(
        &fx,
        &[
            EfkEdit::Resource {
                kind: "model".to_string(),
                index: 0,
                value: "Model/Dragon.efkmodel".to_string(),
            },
            EfkEdit::DynamicInput {
                index: 1,
                value: 2.5,
            },
        ],
    )
    .expect("edits apply");
    let back = parse(&edited).expect("edited bytes re-parse");
    assert_eq!(back.resources[4], vec!["Model/Dragon.efkmodel".to_string()]);
    assert_eq!(back.resources[3], vec!["Sound/se.wav".to_string()]);
    assert_eq!(
        back.resources[0],
        vec!["Texture/Particle100.png".to_string()]
    );
    assert_eq!(back.dynamic_inputs, vec![0.5, 2.5]);
    // Everything not edited survives: a round-trip of the edited
    // file is itself byte-identical, and the node payload / EDIT
    // chunk are untouched.
    assert_eq!(write(&back), edited);
    assert_eq!(back.node_payload, fx.node_payload);
    assert_eq!(back.edit_hash, fx.edit_hash);
}

#[test]
fn dynamic_only_edit_differs_in_exactly_four_bytes() {
    let bytes = specimen();
    let fx = parse(&bytes).expect("specimen parses");
    let edited = apply_edits(
        &fx,
        &[EfkEdit::DynamicInput {
            index: 0,
            value: 0.25,
        }],
    )
    .expect("edit applies");
    assert_eq!(edited.len(), bytes.len());
    let differing = edited
        .iter()
        .zip(bytes.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        differing <= 4,
        "only the f32 span may differ, got {differing}"
    );
    assert_eq!(parse(&edited).unwrap().dynamic_inputs, vec![0.25, 1.0]);
}

#[test]
fn refusals_are_by_name() {
    let fx = parse(&specimen()).expect("specimen parses");
    let err = apply_edits(
        &fx,
        &[EfkEdit::Resource {
            kind: "model".to_string(),
            index: 7,
            value: "Model/X.efkmodel".to_string(),
        }],
    )
    .unwrap_err();
    assert!(err.contains("out of range"), "{err}");
    let err = apply_edits(
        &fx,
        &[EfkEdit::DynamicInput {
            index: 9,
            value: 1.0,
        }],
    )
    .unwrap_err();
    assert!(err.contains("out of range"), "{err}");
    let err = apply_edits(
        &fx,
        &[EfkEdit::Resource {
            kind: "bogus".to_string(),
            index: 0,
            value: "X".to_string(),
        }],
    )
    .unwrap_err();
    assert!(err.contains("unknown resource list kind"), "{err}");
    let err = apply_edits(
        &fx,
        &[EfkEdit::Resource {
            kind: "color".to_string(),
            index: 0,
            value: String::new(),
        }],
    )
    .unwrap_err();
    assert!(err.contains("must not be empty"), "{err}");
}
