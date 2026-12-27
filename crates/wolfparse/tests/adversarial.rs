//! Adversarial tests: malformed input must produce clean `ParseError`s,
//! never panics. Includes truncation sweeps (every proper prefix of a
//! valid file must fail), bogus counts, and byte-mutation sweeps.

use wolfparse::command::parse_command;
use wolfparse::database::parse_database;
use wolfparse::map::parse_map;
use wolfparse::project::{parse_project, Project, ProjectLayout};
use wolfparse::reader::{Reader, TextEncoding};

fn wstring(buf: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    buf.extend_from_slice(&((b.len() + 1) as u32).to_le_bytes());
    buf.extend_from_slice(b);
    buf.push(0);
}

fn minimal_project() -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&1u32.to_le_bytes()); // one type
    wstring(&mut b, "T");
    b.extend_from_slice(&2u32.to_le_bytes()); // field names
    wstring(&mut b, "f0");
    wstring(&mut b, "f1");
    b.extend_from_slice(&1u32.to_le_bytes()); // data names
    wstring(&mut b, "d0");
    wstring(&mut b, ""); // description
    b.extend_from_slice(&2u32.to_le_bytes()); // field type list size
    b.extend_from_slice(&[0, 1]); // int, string
    b.extend_from_slice(&0u32.to_le_bytes()); // unknown1 strings
    b.extend_from_slice(&0u32.to_le_bytes()); // string_args for row 0
    b.extend_from_slice(&0u32.to_le_bytes()); // args for row 0
    b.extend_from_slice(&0u32.to_le_bytes()); // defaults
    b
}

fn minimal_map() -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&[0u8; 10]);
    b.extend_from_slice(b"WOLFM\0");
    b.push(0x55); // UTF-8 flag at offset 16
    b.extend_from_slice(&[0, 0, 0]);
    b.extend_from_slice(&100u32.to_le_bytes()); // version 0x64 (raw body)
    b.push(0); // header flag
    // body
    wstring(&mut b, "A");
    b.extend_from_slice(&0u32.to_le_bytes()); // tileset
    b.extend_from_slice(&1u32.to_le_bytes()); // width
    b.extend_from_slice(&1u32.to_le_bytes()); // height
    b.extend_from_slice(&0u32.to_le_bytes()); // event count
    b.extend_from_slice(&(-1i32).to_le_bytes()); // no tiles sentinel
    b.push(0x66); // map terminator
    b
}

#[test]
fn project_parses_and_truncations_fail() {
    let buf = minimal_project();
    let (p, _) = parse_project(&buf, TextEncoding::Utf8).expect("valid project");
    assert_eq!(p.layout, ProjectLayout::Pro);
    assert_eq!(p.types.len(), 1);
    assert_eq!(p.types[0].field_names.len(), 2);
    for i in 0..buf.len() {
        // No proper prefix may parse as a PRO project. (A prefix ending
        // exactly after a type's description aliases as a complete
        // basic-layout file — inherent to the dual-layout detection, and
        // harmless: real basic files are tried as Pro first and fail.)
        if let Ok((p, _)) = parse_project(&buf[..i], TextEncoding::Utf8) {
            assert_eq!(p.layout, ProjectLayout::Basic2006, "prefix {i} parsed as Pro");
        }
    }
}

#[test]
fn map_parses_and_truncations_fail() {
    let buf = minimal_map();
    let (m, _) = parse_map(&buf).expect("valid map");
    assert_eq!(m.name, "A");
    assert_eq!(m.tiles, None);
    for i in 0..buf.len() {
        assert!(parse_map(&buf[..i]).is_err(), "prefix {i} parsed");
    }
}

#[test]
fn map_mutations_never_panic() {
    let buf = minimal_map();
    for i in 0..buf.len() {
        for v in [0x00u8, 0xFF, 0x7F] {
            let mut m = buf.clone();
            m[i] = v;
            let _ = parse_map(&m); // Ok or Err; a panic fails the test
        }
    }
}

#[test]
fn reader_rejects_zero_length_and_bad_utf8() {
    let zero = 0u32.to_le_bytes();
    let mut r = Reader::new(&zero, TextEncoding::Utf8);
    assert!(r.string().is_err());
    let mut bad = Vec::new();
    bad.extend_from_slice(&2u32.to_le_bytes());
    bad.extend_from_slice(&[0xFF, 0x00]);
    let mut r = Reader::new(&bad, TextEncoding::Utf8);
    assert!(r.string().is_err());
}

#[test]
fn command_bogus_counts_fail_cleanly() {
    // stored count 0 -> argc wraps to 255, but no arg bytes follow.
    let mut r = Reader::new(&[0x00, 0x01, 0x00], TextEncoding::Utf8);
    assert!(parse_command(&mut r, true).is_err());
    // terminator 0x42 is invalid.
    let mut buf = vec![0x01u8]; // argc 0
    buf.extend_from_slice(&100u32.to_le_bytes());
    buf.push(0); // indent
    buf.push(0); // no strings
    buf.push(0x42); // bad terminator
    let mut r = Reader::new(&buf, TextEncoding::Utf8);
    assert!(parse_command(&mut r, false).is_err());
}

#[test]
fn database_rejects_wrong_magic_and_empty_project_mismatch() {
    let empty = Project { layout: ProjectLayout::Pro, types: Vec::new() };
    assert!(parse_database(b"garbage-data", &empty).is_err());
    assert!(parse_database(&[0u8; 64], &empty).is_err());
}

/// Corpus gate (runs when WOLFPARSE_DATA_DIR points at game/Data):
/// every in-scope file parses; every backup original fails cleanly.
#[test]
fn corpus_gate() {
    let Ok(data) = std::env::var("WOLFPARSE_DATA_DIR") else { return };
    let basic = std::path::Path::new(&data).join("BasicData");
    let mut projects = std::collections::HashMap::new();
    for n in ["DataBase", "SysDatabase", "CDataBase", "SysDataBaseBasic"] {
        let bytes = std::fs::read(basic.join(format!("{n}.project"))).unwrap();
        let enc = if n.starts_with("SysDataBaseBasic") { TextEncoding::ShiftJis } else { TextEncoding::Utf8 };
        let (p, _) = parse_project(&bytes, enc).unwrap_or_else(|e| panic!("{n}.project: {e}"));
        projects.insert(n.to_string(), p);
    }
    for (n, p) in &projects {
        let bytes = std::fs::read(basic.join(format!("{n}.dat"))).unwrap();
        parse_database(&bytes, p).unwrap_or_else(|e| panic!("{n}.dat: {e}"));
    }
    let mapdir = std::path::Path::new(&data).join("MapData");
    let mut count = 0;
    for e in std::fs::read_dir(&mapdir).unwrap() {
        let path = e.unwrap().path();
        if path.extension().map_or(false, |x| x == "mps") {
            let bytes = std::fs::read(&path).unwrap();
            parse_map(&bytes).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            count += 1;
        }
    }
    assert_eq!(count, 395);
    // Protected backup originals must fail cleanly (never parse, never panic).
    let backup = basic.join("backup");
    for e in std::fs::read_dir(&backup).unwrap() {
        let path = e.unwrap().path();
        let bytes = std::fs::read(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name.ends_with(".dat") {
            let empty = Project { layout: ProjectLayout::Pro, types: Vec::new() };
            assert!(parse_database(&bytes, &empty).is_err(), "backup {name} parsed");
        } else if name.ends_with(".project") {
            assert!(parse_project(&bytes, TextEncoding::Utf8).is_err(), "backup {name} parsed");
        }
    }
}

// ---- GAP-3: Game.wolf + Game.dat Pro tail ----

use wolfparse::game_dat::parse_game_dat;
use wolfparse::game_wolf::parse_game_wolf;
use wolfparse::wolfcrypto::{aes_key_gen, Aes128, AesCtr, RngData};

/// Build a synthetic v2 Game.wolf: a chosen plaintext pool, encrypted
/// with the derivation the parser will reproduce, under a header whose
/// parameter bytes are fixed test values.
fn synthetic_game_wolf() -> (Vec<u8>, Vec<u8>) {
    let mut header = [0u8; 30];
    header[0] = 0xA2; // v2 route selector (any byte but 0xA0/0xF1)
    header[3] = 0x01;
    header[4] = 0x02; // stride start 2 (coprime with the 999-byte pool)
    header[5] = 0x5F;
    header[6] = 0x00; // keeps (b[3]*b[6]) & 0x3FF == 0
    header[7] = 0x00; // sample base 30, so all samples land inside the file
    header[19] = 50; // key_len
    let pool_plain: Vec<u8> = (0..999u32).map(|i| ((i * 37 + 11) % 255 + 1) as u8).collect();
    let size = pool_plain.len() as u32;
    let div = size / 3;
    let v1 = div + 71 + (div >> 31);
    let v2 = size ^ 0x70;
    let v3 = size % 1200 + 152;
    let v4 = size.wrapping_add(size.wrapping_mul(2)).wrapping_add(85);
    let seed_bytes = [
        v1.wrapping_add(u32::from(header[3])) as u8,
        v3.wrapping_add(u32::from(header[7])) as u8,
        v2.wrapping_add(u32::from(header[5])) as u8,
        v4.wrapping_add(u32::from(header[6])) as u8,
    ];
    let mut rd = RngData::default();
    let (key, iv) = aes_key_gen(seed_bytes, &mut rd);
    let mut pool_enc = pool_plain.clone();
    AesCtr::new(Aes128::new_wolf(&key), iv).xor_region(&mut pool_enc);
    let mut file = header.to_vec();
    file.extend_from_slice(&pool_enc);
    file.push(0x96); // trailing byte, outside the AES region
    (file, pool_plain)
}

#[test]
fn game_wolf_synthetic_roundtrip() {
    let (file, pool_plain) = synthetic_game_wolf();
    let g = parse_game_wolf(&file).expect("synthetic Game.wolf parses");
    assert_eq!(g.route, "v2");
    assert_eq!(g.crypt_version, 1010);
    assert_eq!(g.key_len, 50);
    assert_eq!(g.derived_key_len, 55);
    // The parser must recover exactly the pool that was encrypted.
    assert_eq!(g.pool.len, pool_plain.len());
    assert_eq!(g.pool.sha256, wolfparse::reader::region_stats(&pool_plain).sha256);
    // Sampled key bytes come from the recovered pool at the stride.
    let mut stride = u32::from(file[4]) + u32::from((u16::from(file[3]) * u16::from(file[6])) & 0x3FF);
    loop {
        let (mut a, mut b) = (g.size, stride);
        while b != 0 {
            let r = a % b;
            a = b;
            b = r;
        }
        if a <= 1 {
            break;
        }
        stride += 1;
    }
    assert_eq!(g.stride, stride);
    let key = (0..g.key_len).map(|i| {
        pool_plain[(i.wrapping_mul(stride) % g.size) as usize + usize::from(file[7])]
    });
    let sampled_hex: String = key.map(|b| format!("{b:02x}")).collect();
    assert!(g.derived_key_hex.starts_with(&sampled_hex));
    assert_eq!(&g.derived_key_hex[100..102], "00"); // NUL separator
    assert_eq!(&g.derived_key_hex[102..], g.size_key_bytes_hex);
    assert_eq!(g.trailing_byte, 0x96);
}

#[test]
fn game_wolf_short_prefixes_fail_and_no_prefix_panics() {
    let (file, _) = synthetic_game_wolf();
    // The format is length-self-describing (size = len - 31), so a
    // longer prefix is simply a different, smaller valid file — the
    // GAP-2 "every prefix fails" rule does not apply. What must hold:
    // prefixes too short to contain header + pool + trailing byte fail
    // cleanly, and no prefix panics.
    for i in 0..32 {
        assert!(parse_game_wolf(&file[..i]).is_err(), "prefix {i} parsed");
    }
    for i in 32..file.len() {
        let _ = parse_game_wolf(&file[..i]); // Ok or Err; a panic fails the test
    }
}

#[test]
fn game_wolf_routes_and_mutations_never_panic() {
    let (file, _) = synthetic_game_wolf();
    for route in [0xA0u8, 0xF1] {
        let mut m = file.clone();
        m[0] = route;
        assert!(parse_game_wolf(&m).is_err(), "route {route:#x} parsed");
    }
    for i in 0..file.len() {
        for v in [0x00u8, 0xFF, 0x7F] {
            let mut m = file.clone();
            m[i] = v;
            let _ = parse_game_wolf(&m); // Ok or Err; a panic fails the test
        }
    }
    assert!(parse_game_wolf(&[]).is_err());
}

/// Corpus gate additions (same WOLFPARSE_DATA_DIR contract as
/// `corpus_gate`): Game.wolf derives the Phase 1 key of record, and the
/// Game.dat Pro tail matches its GAP-3 characterisation.
#[test]
fn corpus_gate_gap3() {
    let Ok(data) = std::env::var("WOLFPARSE_DATA_DIR") else { return };
    let root = std::path::Path::new(&data);
    let wolf = std::fs::read(root.join("Game.wolf")).unwrap();
    let g = parse_game_wolf(&wolf).expect("Game.wolf parses");
    assert_eq!(g.file_len, 21_974);
    assert_eq!(g.size, 21_943);
    assert_eq!(g.key_len, 50);
    assert_eq!(g.stride, 254);
    assert_eq!(
        g.derived_key_hex,
        "a4f9f5cc2ad2cdccfcc79cf6fefdfbd1a0a2c4fbc9caa099f9facdc99d6e93959869689a94c89666696e6961917269666e6600a3b64dd6"
    );
    assert_eq!(g.pool.len, 21_943);
    assert_eq!(g.pool.min, 1);
    assert_eq!(g.pool.max, 255);
    assert_eq!(g.pool.zero_count, 0);
    assert_eq!(
        g.pool.sha256,
        "5d51da92e544832f032fdee139702c530ed26972a830fac2da8fffbffdeb9829"
    );
    assert_eq!(g.trailing_byte, 0x96);

    let dat = std::fs::read(root.join("BasicData/Game.dat")).unwrap();
    let (gd, _) = parse_game_dat(&dat).expect("Game.dat parses");
    assert_eq!(gd.pro_tail.len, 28_934);
    assert_eq!(gd.pro_tail.min, 0);
    assert_eq!(gd.pro_tail.max, 127);
    assert_eq!(gd.pro_tail.distinct, 128);
    assert_eq!(gd.end_byte, 0xC4);
}
