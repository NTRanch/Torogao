//! Synthetic-specimen tests: a minimal valid `.efkefc` built in
//! code, plus the adversarial set (bad magic, truncation,
//! unsupported versions by name, INFO/BIN_ table mismatch) and the
//! twin-run determinism gate.
use efk_player::{parse, play};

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

fn resource_table() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&1i32.to_le_bytes()); // color: 1 path
    out.extend_from_slice(&path_entry("Texture/Particle100.png"));
    for _ in 0..5 {
        out.extend_from_slice(&0i32.to_le_bytes());
    }
    out
}

fn chunk(tag: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(tag);
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(body);
    out
}

fn specimen(info_version: i32, skfe_version: i32) -> Vec<u8> {
    let mut info = Vec::new();
    info.extend_from_slice(&info_version.to_le_bytes());
    info.extend_from_slice(&resource_table());
    if info_version >= 1607 {
        info.extend_from_slice(&0i32.to_le_bytes()); // curves list
    }
    let mut bin = Vec::new();
    bin.extend_from_slice(b"SKFE");
    bin.extend_from_slice(&skfe_version.to_le_bytes());
    bin.extend_from_slice(&resource_table());
    if skfe_version >= 1607 {
        bin.extend_from_slice(&0i32.to_le_bytes()); // curves list
    }
    bin.extend_from_slice(&2i32.to_le_bytes()); // dynamic inputs
    bin.extend_from_slice(&0.5f32.to_le_bytes());
    bin.extend_from_slice(&1.0f32.to_le_bytes());
    bin.extend_from_slice(&7i32.to_le_bytes()); // post-dynamic word
    bin.extend_from_slice(&[1u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]); // node payload
    let mut out = Vec::new();
    out.extend_from_slice(b"EFKE");
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&chunk(b"INFO", &info));
    out.extend_from_slice(&chunk(b"EDIT", &[0x78, 0x9c, 1, 2, 3]));
    out.extend_from_slice(&chunk(b"BIN_", &bin));
    out
}

#[test]
fn parses_synthetic_specimen() {
    let fx = parse(&specimen(1500, 1500)).expect("valid specimen");
    assert_eq!(fx.info_version, 1500);
    assert_eq!(fx.skfe_version, 1500);
    assert_eq!(fx.resources[0], vec!["Texture/Particle100.png".to_string()]);
    assert_eq!(fx.resource_total(), 1);
    assert_eq!(fx.dynamic_inputs, vec![0.5, 1.0]);
    assert_eq!(fx.post_dynamic_word, 7);
    assert_eq!(fx.node_payload.len(), 12);
}

#[test]
fn parses_legacy_skfe_15() {
    let fx = parse(&specimen(1500, 15)).expect("legacy specimen");
    assert_eq!(fx.skfe_version, 15);
}

#[test]
fn refuses_bad_magic() {
    let mut bad = specimen(1500, 1500);
    bad[0] = b'X';
    assert_eq!(parse(&bad).unwrap_err(), "bad magic: not an EFKE container");
}

#[test]
fn refuses_truncated() {
    let full = specimen(1500, 1500);
    let cut = &full[..full.len() - 5];
    assert!(parse(cut).unwrap_err().contains("truncated"));
}

#[test]
fn refuses_unsupported_versions_by_name() {
    assert_eq!(
        parse(&specimen(1700, 1500)).unwrap_err(),
        "unsupported INFO version 1700"
    );
    assert_eq!(
        parse(&specimen(1500, 9999)).unwrap_err(),
        "unsupported SKFE version 9999"
    );
}

#[test]
fn refuses_table_mismatch() {
    let mut bytes = specimen(1500, 1500);
    // Corrupt one byte inside the BIN_ copy of the texture path:
    // find the second occurrence of "Texture" and flip a letter.
    let needle = b"T\0e\0x\0t\0u\0r\0e\0";
    let positions: Vec<usize> = bytes
        .windows(needle.len())
        .enumerate()
        .filter(|(_, w)| *w == needle)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(positions.len(), 2);
    bytes[positions[1] + 2] = b'a';
    assert_eq!(
        parse(&bytes).unwrap_err(),
        "resource table mismatch between INFO and BIN_"
    );
}

#[test]
fn twin_run_is_byte_identical() {
    let fx = parse(&specimen(1610, 1610)).expect("valid specimen");
    let a = play::play(&fx, 600);
    let b = play::play(&fx, 600);
    assert_eq!(a.state_hash, b.state_hash);
    assert_eq!(a.trace, b.trace);
    assert_eq!(a.frames, 600);
}
