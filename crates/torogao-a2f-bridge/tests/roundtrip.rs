//! Gate tests for the bridge core.
//!
//! - round trip: a document serialises and re-reads to a census
//!   pass against itself, channel-for-channel.
//! - import: a frame-major SDK-style export converts, with the
//!   alias rename on record.
//! - positive control: a deliberately misnamed channel MUST be
//!   refused by the importer (this is the control that proves the
//!   no-silent-loss law is load-bearing, not decorative).
//! - determinism: same input bytes -> byte-identical document,
//!   proven by double-run hash.

use torogao_a2f_bridge::{BridgeError, CurveSet, census, fixture, import_a2f_json};

fn sdk_export(names: &[&str], frames: usize) -> Vec<u8> {
    let weights: Vec<Vec<f32>> = (0..frames)
        .map(|f| {
            names
                .iter()
                .enumerate()
                .map(|(ci, _)| ((f * 7 + ci * 13) % 10) as f32 / 10.0)
                .collect()
        })
        .collect();
    serde_json::json!({
        "fps": 30,
        "blendshapeNames": names,
        "weights": weights,
    })
    .to_string()
    .into_bytes()
}

#[test]
fn round_trip_census_passes() {
    let set = fixture::fixture().expect("fixture");
    let bytes = set.to_bytes().expect("serialise");
    let back = CurveSet::from_bytes(&bytes).expect("re-read");
    let report = census(&set, &back, 0.0);
    assert!(report.pass, "round trip census failed: {report:?}");
    assert!(report.only_in_a.is_empty() && report.only_in_b.is_empty());
}

#[test]
fn import_frame_major_with_alias_rename_on_record() {
    let input = sdk_export(&["jawOpen", "eyeBlink_L", "mouthSmileRight"], 12);
    let (set, report) = import_a2f_json(&input, "test-model", false).expect("import");
    assert_eq!(set.frame_count, 12);
    assert!(set.channel("jawOpen").is_some());
    assert!(set.channel("eyeBlinkLeft").is_some(), "alias must land");
    assert_eq!(
        report.renamed,
        vec![("eyeBlink_L".to_string(), "eyeBlinkLeft".to_string())]
    );
}

#[test]
fn positive_control_misnamed_channel_is_refused() {
    // "jawOpenn" is in no registry and no alias row: the importer
    // must refuse the whole document, naming the channel.
    let input = sdk_export(&["jawOpen", "jawOpenn"], 4);
    match import_a2f_json(&input, "test-model", false) {
        Err(BridgeError::UnmappedChannels(names)) => {
            assert_eq!(names, vec!["jawOpenn".to_string()]);
        }
        other => panic!("expected UnmappedChannels refusal, got {other:?}"),
    }
    // And under --allow-unmapped it is excluded ON RECORD.
    let (set, report) = import_a2f_json(&input, "test-model", true).expect("import");
    assert!(set.channel("jawOpen").is_some());
    assert_eq!(report.unmapped, vec!["jawOpenn".to_string()]);
}

#[test]
fn determinism_double_run_hash() {
    let input = sdk_export(&["jawOpen", "mouthClose", "browInnerUp"], 40);
    let (a, _) = import_a2f_json(&input, "test-model", false).expect("import a");
    let (b, _) = import_a2f_json(&input, "test-model", false).expect("import b");
    assert_eq!(a.to_bytes().unwrap(), b.to_bytes().unwrap());
    assert_eq!(a.sha256_hex().unwrap(), b.sha256_hex().unwrap());
}

#[test]
fn census_names_a_dropped_channel() {
    let full = fixture::fixture().expect("fixture");
    let mut partial = full.clone();
    partial.channels.retain(|c| c.name != "jawOpen");
    let report = census(&full, &partial, 0.0);
    assert!(!report.pass);
    assert_eq!(report.only_in_a, vec!["jawOpen".to_string()]);
}
