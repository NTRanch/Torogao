//! Stage 3 writer tests: synthetic round-trips for all three
//! formats. write(parse(bytes)) must equal the specimen bytes
//! exactly, and a second round-trip must be idempotent. The
//! INFO 1710 refusal stays by name (out of scope, separate
//! Owner decision).

use efk_player::mat::{parse_mat, write_mat};
use efk_player::model::{parse_model, write_model};
use efk_player::{parse, write};

// ---- .efkefc specimen (same layout as tests/synthetic.rs) ----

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
    out.extend_from_slice(&1i32.to_le_bytes());
    out.extend_from_slice(&path_entry("Texture/Particle100.png"));
    // Runtime order in BIN_ is [color, normal, distortion, sound,
    // model, material]; INFO swaps sound/model. Two non-empty
    // lists in the swapped slots prove the writer is not
    // re-deriving one table from the other.
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out
}

fn info_table() -> Vec<u8> {
    let mut out = resource_table();
    out.extend_from_slice(&1i32.to_le_bytes()); // model (INFO slot 3)
    out.extend_from_slice(&path_entry("Model/Skull.efkmodel"));
    out.extend_from_slice(&1i32.to_le_bytes()); // sound (INFO slot 4)
    out.extend_from_slice(&path_entry("Sound/se.wav"));
    out.extend_from_slice(&0i32.to_le_bytes());
    out
}

fn bin_table() -> Vec<u8> {
    let mut out = resource_table();
    out.extend_from_slice(&1i32.to_le_bytes()); // sound (BIN_ slot 3)
    out.extend_from_slice(&path_entry("Sound/se.wav"));
    out.extend_from_slice(&1i32.to_le_bytes()); // model (BIN_ slot 4)
    out.extend_from_slice(&path_entry("Model/Skull.efkmodel"));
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

fn specimen(info_version: i32, skfe_version: i32) -> Vec<u8> {
    let mut info = Vec::new();
    info.extend_from_slice(&info_version.to_le_bytes());
    info.extend_from_slice(&info_table());
    if info_version >= 1607 {
        info.extend_from_slice(&0i32.to_le_bytes());
    }
    let mut bin = Vec::new();
    bin.extend_from_slice(b"SKFE");
    bin.extend_from_slice(&skfe_version.to_le_bytes());
    bin.extend_from_slice(&bin_table());
    if skfe_version >= 1607 {
        bin.extend_from_slice(&0i32.to_le_bytes());
    }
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
fn efkefc_round_trip_is_byte_identical() {
    for (info, skfe) in [(1500, 1500), (1500, 15), (1610, 1610)] {
        let bytes = specimen(info, skfe);
        let written = write(&parse(&bytes).expect("specimen parses"));
        assert_eq!(written, bytes, "info={info} skfe={skfe}");
        let again = write(&parse(&written).expect("written bytes re-parse"));
        assert_eq!(again, written, "idempotent info={info} skfe={skfe}");
    }
}

#[test]
fn efkefc_info_1710_still_refused_by_name() {
    assert_eq!(
        parse(&specimen(1710, 1610)).unwrap_err(),
        "unsupported INFO version 1710"
    );
}

// ---- .efkmodel specimens (same layouts as tests/companion.rs) ----

fn push_i32(v: &mut Vec<u8>, n: i32) {
    v.extend_from_slice(&n.to_le_bytes());
}
fn push_f32(v: &mut Vec<u8>, n: f32) {
    v.extend_from_slice(&n.to_le_bytes());
}
fn push_str(v: &mut Vec<u8>, s: &str) {
    push_i32(v, (s.len() + 1) as i32);
    v.extend_from_slice(s.as_bytes());
    v.push(0);
}
fn push_chunk(v: &mut Vec<u8>, tag: &[u8; 4], body: &[u8]) {
    v.extend_from_slice(tag);
    push_i32(v, body.len() as i32);
    v.extend_from_slice(body);
}

fn vertex_bytes() -> Vec<u8> {
    let mut v = Vec::new();
    for i in 0..3 {
        for k in 0..14 {
            push_f32(&mut v, (i * 14 + k) as f32 * 0.25);
        }
        v.extend_from_slice(&[255, 128, 0, 255]);
    }
    v
}

fn model_v3() -> Vec<u8> {
    let mut v = Vec::new();
    push_i32(&mut v, 3);
    push_i32(&mut v, 1);
    push_i32(&mut v, 3);
    v.extend_from_slice(&vertex_bytes());
    push_i32(&mut v, 1);
    push_i32(&mut v, 0);
    push_i32(&mut v, 1);
    push_i32(&mut v, 2);
    push_f32(&mut v, 0.05);
    v
}

fn model_v5() -> Vec<u8> {
    let mut v = Vec::new();
    push_i32(&mut v, 5);
    push_f32(&mut v, 0.1);
    push_i32(&mut v, 1);
    push_i32(&mut v, 1);
    push_i32(&mut v, 3);
    v.extend_from_slice(&vertex_bytes());
    push_i32(&mut v, 1);
    push_i32(&mut v, 2);
    push_i32(&mut v, 1);
    push_i32(&mut v, 0);
    v
}

#[test]
fn efkmodel_round_trip_is_byte_identical() {
    for bytes in [model_v3(), model_v5()] {
        let written = write_model(&parse_model(&bytes).expect("model parses"));
        assert_eq!(written, bytes);
        let again = write_model(&parse_model(&written).expect("written model re-parses"));
        assert_eq!(again, written);
    }
}

// ---- .efkmat specimen (same layout as tests/companion.rs) ----

fn mat_specimen() -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(b"EFKM");
    push_i32(&mut v, 1610);
    v.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
    let mut desc = Vec::new();
    for w in [2, 0, 1, 256, 65536, 65536, 16777216, 0] {
        push_i32(&mut desc, w);
    }
    push_chunk(&mut v, b"DESC", &desc);
    let mut prm = Vec::new();
    for w in [1, 0, 0, 0, 0, 1] {
        push_i32(&mut prm, w);
    }
    push_str(&mut prm, "Sprite");
    push_str(&mut prm, "efk_texture_1");
    push_str(&mut prm, "../Texture/a.png");
    for w in [0, 1, 1, 0, 0] {
        push_i32(&mut prm, w);
    }
    push_i32(&mut prm, 1);
    push_str(&mut prm, "Speed");
    push_str(&mut prm, "efk_uniform_1");
    for w in [0, 10, 1] {
        push_i32(&mut prm, w);
    }
    for f in [0.5, 0.25, 0.0, 0.0] {
        push_f32(&mut prm, f);
    }
    push_chunk(&mut v, b"PRM_", &prm);
    push_chunk(&mut v, b"PRM2", &[9, 9, 9, 9]);
    push_chunk(&mut v, b"E_CD", &[7, 7]);
    let code = "$F3$ baseColor = $F3$(0.0,0.0,0.0);\n\0";
    let mut gene = Vec::new();
    push_i32(&mut gene, code.len() as i32);
    gene.extend_from_slice(code.as_bytes());
    push_chunk(&mut v, b"GENE", &gene);
    push_chunk(&mut v, b"DATA", b"{\"Nodes\":[]}\0");
    v
}

#[test]
fn efkmat_round_trip_is_byte_identical() {
    let bytes = mat_specimen();
    let written = write_mat(&parse_mat(&bytes).expect("mat parses"));
    assert_eq!(written, bytes);
    let again = write_mat(&parse_mat(&written).expect("written mat re-parses"));
    assert_eq!(again, written);
}
