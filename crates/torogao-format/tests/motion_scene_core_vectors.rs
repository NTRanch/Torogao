//! Torogao's leg of the `motion-scene-core` shared vectors: the
//! neutral scene over this crate's clip stack reproduces the
//! committed reference bit for bit. The other engine compares
//! its own run against the same file.
//!
//! The reference is this engine's output. Regenerate it with
//! `MOTION_SCENE_REFERENCE_OUT=<path>`.

#[path = "../../motion-scene-core/tests/support/mod.rs"]
mod support;

use serde_json::{Map, Value, json};
use torogao_format::FormatClipEngine;
use torogao_format::motion_clip_eval::parse_clip2;

fn measured() -> Value {
    let vectors = support::vectors();
    let frames = support::run(&FormatClipEngine, &vectors, "pair");
    let mut clips = Map::new();
    for (name, doc) in vectors["clips"].as_object().expect("clips") {
        let clip = parse_clip2(&serde_json::to_vec(doc).expect("serialises")).expect("parses");
        let samples: Vec<Value> = clip
            .channels
            .iter()
            .map(|c| {
                (clip.range.start..=clip.range.end)
                    .map(|f| c.sample(f as f64))
                    .collect()
            })
            .collect();
        clips.insert(name.clone(), json!(samples));
    }
    json!({
        "structure": frames.iter().map(support::structure).collect::<Vec<_>>(),
        "channels": frames.iter().map(support::channels).collect::<Vec<_>>(),
        "clips": clips,
    })
}

#[test]
fn neutral_scene_reproduces_the_reference_exactly() {
    let measured = measured();
    if let Ok(path) = std::env::var("MOTION_SCENE_REFERENCE_OUT") {
        std::fs::write(path, format!("{measured}\n")).expect("reference writes");
        return;
    }
    let text = include_str!("../../motion-scene-core/reference.json");
    let reference: Value = serde_json::from_str(text).expect("reference is JSON");
    assert_eq!(reference["structure"].as_array().map(Vec::len), Some(160));
    assert_eq!(measured, reference);
}

#[test]
fn character_order_is_invisible_over_this_engine() {
    let vectors = support::vectors();
    let forward = support::run(&FormatClipEngine, &vectors, "pair");
    let reversed = support::run(&FormatClipEngine, &vectors, "pair-reversed");
    for (a, b) in forward.iter().zip(&reversed) {
        assert_eq!(support::structure(a), support::structure(b));
        assert_eq!(support::channels(a), support::channels(b));
    }
}
