//! Binding controls: the derived binding must be deterministic,
//! stable across a save/load round trip (the frozen puppet's
//! guarantee), and sensitive to document change.

use torogao_paint::Document;
use torogao_plastic::{binding_for, binding_for_saved};

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "torogao-plastic-test-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn binding_is_deterministic_and_round_trip_stable() {
    let mut doc = Document::new_empty(64, 48).unwrap();
    let first = binding_for(&mut doc, "test/char").unwrap();
    assert_eq!(first.width, 64);
    assert_eq!(first.height, 48);
    assert_eq!(first.asset_id, "test/char");
    assert_eq!(first.sha256.len(), 64);
    assert!(
        first
            .sha256
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
    let second = binding_for(&mut doc, "test/char").unwrap();
    assert_eq!(first, second, "same document, same binding");

    // Save explicitly and derive from the loaded document: the
    // binding must not move, or no frozen puppet could ever
    // verify against a reloaded paint document.
    let dir = scratch("roundtrip");
    torogao_paint::save_document(&mut doc, &dir).unwrap();
    let loaded = binding_for_saved(&dir, "test/char").unwrap();
    assert_eq!(first, loaded);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn binding_changes_with_the_document() {
    let mut doc = Document::new_empty(64, 48).unwrap();
    let before = binding_for(&mut doc, "test/char").unwrap();
    doc.add_layer("sway".to_string()).unwrap();
    let after = binding_for(&mut doc, "test/char").unwrap();
    assert_ne!(before.sha256, after.sha256);
    assert_eq!(before.width, after.width);
}
