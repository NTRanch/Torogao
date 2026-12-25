//! KAT battery for the 0.551 NRBF replay interop (nrbf0551).
//!
//! Fixtures are artefacts manufactured by the estate's own
//! isolated-seat runs of the original 0.551 build on 2026-12-25
//! (two recorded stage-1 replays and the save files the game
//! wrote around them; banked as evidence-of-record in
//! `p-primo-maji-nrbf-captures-20261225`). The gate is byte-level:
//! every captured NRBF stream must re-emit byte-identically from
//! the semantic model, in both directions.

use torogao_maji_iki_core::nrbf0551::{
    DetReplay, ListElem, PlaField, base64_decode, deserialize_start_state, read_nrbf,
    serialize_start_state, start_state_from_text, start_state_to_text, write_nrbf,
};
use torogao_maji_iki_core::save::gzip_decompress;

const RUN1_TEXT: &str = include_str!("fixtures/nrbf/run1_start_state.txt");
const RUN2_TEXT: &str = include_str!("fixtures/nrbf/run2_start_state.txt");
const RUN1_GZ: &[u8] = include_bytes!("fixtures/nrbf/run1.detreplay.gz");
const RUN2_GZ: &[u8] = include_bytes!("fixtures/nrbf/run2.detreplay.gz");

fn payload_nrbf(text: &str) -> Vec<u8> {
    let gz = base64_decode(text.trim()).unwrap();
    gzip_decompress(&gz).unwrap()
}

/// Every captured NRBF stream (the two replay payloads plus all
/// 42 save-file streams) re-emits byte-identically through the
/// generic graph layer. The `.dat` fixtures carry the original's
/// trailing 24-byte Base64-MD5 tag after the NRBF stream; the
/// stream portion is what is round-tripped here.
#[test]
fn graph_round_trip_over_the_whole_capture_corpus() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/nrbf/streams");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    assert_eq!(files.len(), 44, "the capture corpus is 44 streams");
    for path in files {
        let raw = std::fs::read(&path).unwrap();
        let stream: &[u8] = if path.extension().is_some_and(|e| e == "dat") {
            &raw[..raw.len() - 24]
        } else {
            &raw[..]
        };
        let graph =
            read_nrbf(stream).unwrap_or_else(|e| panic!("{}: read failed: {e}", path.display()));
        let out = write_nrbf(&graph).unwrap();
        assert_eq!(out, stream, "{}: re-emission differs", path.display());
    }
}

fn check_start_state(text: &str, skill: (usize, i32, usize), lv: i32, marks: i32) {
    let nrbf = payload_nrbf(text);
    let state = start_state_from_text(text.trim()).unwrap();
    assert_eq!(state.data_version, 42);
    // Estate Serialize == original bytes, byte for byte.
    assert_eq!(serialize_start_state(&state).unwrap(), nrbf);
    // Estate Deserialize of the original bytes == the state, and
    // the text envelope round-trips at the NRBF layer.
    let again = deserialize_start_state(&nrbf).unwrap();
    assert_eq!(again, state);
    let text2 = start_state_to_text(&state).unwrap();
    assert_eq!(payload_nrbf(&text2), nrbf);
    // Spot semantics (Pla schema positions of record).
    assert_eq!(state.pla_fields[0], PlaField::Int(42)); // DataVersion
    assert_eq!(state.pla_fields[6], PlaField::Int(lv)); // Lv
    assert_eq!(state.pla_fields[15], PlaField::Int(marks)); // Marks
    assert_eq!(state.pla_fields[248], PlaField::ExtraDataEmpty);
    let skill_list = &state.lists[0];
    assert_eq!(
        (
            skill_list.size,
            skill_list.version,
            skill_list.elements.len()
        ),
        skill
    );
    // kinstock holds the stock-name string instance (27 copies).
    let kinstock = &state.lists[9];
    assert_eq!(kinstock.size, 27);
    let stock = match &state.pla_fields[49] {
        PlaField::Text(i) => *i,
        other => panic!("stock_name_1 is not text: {other:?}"),
    };
    assert!(
        kinstock
            .elements
            .iter()
            .take(27)
            .all(|e| *e == ListElem::Text(stock))
    );
}

#[test]
fn kat_run1_start_state_byte_identical() {
    check_start_state(RUN1_TEXT, (153, 159, 256), 1, 10);
}

#[test]
fn kat_run2_start_state_byte_identical() {
    check_start_state(RUN2_TEXT, (153, 159, 256), 1, 10);
}

#[test]
fn detreplay_run1_decodes_end_to_end() {
    let replay = DetReplay::from_gz_bytes(RUN1_GZ).unwrap();
    assert_eq!(replay.stage(), Some(1));
    assert_eq!(replay.seed(), Some(20251225));
    assert_eq!(replay.frames_total(), Some(38280));
    assert_eq!(replay.frame_input_total(), 38280);
    assert_eq!(replay.start_state.data_version, 42);
    assert_eq!(
        serialize_start_state(&replay.start_state).unwrap(),
        payload_nrbf(RUN1_TEXT)
    );
    assert!(!replay.body.is_empty());
}

#[test]
fn detreplay_run2_decodes_end_to_end() {
    let replay = DetReplay::from_gz_bytes(RUN2_GZ).unwrap();
    assert_eq!(replay.stage(), Some(1));
    assert_eq!(replay.seed(), Some(20251225));
    assert_eq!(replay.frames_total(), Some(21888));
    assert_eq!(replay.frame_input_total(), 21888);
    assert_eq!(replay.start_state.data_version, 42);
    assert_eq!(
        serialize_start_state(&replay.start_state).unwrap(),
        payload_nrbf(RUN2_TEXT)
    );
    assert!(!replay.body.is_empty());
}
