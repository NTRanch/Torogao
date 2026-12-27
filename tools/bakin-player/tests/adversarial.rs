//! Adversarial half of the gate: malformed inputs fail by name,
//! never by panic, hang, or silent misread. Positive paths are
//! covered by the synthetic pack below and by the specimen test.

use bakin_player::inflate;
use bakin_player::md5;
use bakin_player::rbpack::{self, PackError};
use bakin_player::rbr::{self, RbrError};

/// Encrypt (add) with the rbpack cipher — the inverse of
/// `rbpack::decrypt`.
fn encrypt(buf: &[u8], key: &[u8; 16], start: u64) -> Vec<u8> {
    let rot = (start % 16) as usize;
    buf.iter()
        .enumerate()
        .map(|(i, b)| b.wrapping_add(key[(i + rot) % 16]))
        .collect()
}

/// A minimal valid zip holding one stored member, "a.txt" = "hi".
/// The member payload is ciphered with the entry key at start 0,
/// exactly as the real pack stores it (encrypt-then-store).
fn mini_zip() -> Vec<u8> {
    let mut z = Vec::new();
    // Local header.
    z.extend_from_slice(b"PK\x03\x04");
    z.extend_from_slice(&20u16.to_le_bytes()); // version needed
    z.extend_from_slice(&0u16.to_le_bytes()); // flags
    z.extend_from_slice(&0u16.to_le_bytes()); // method: stored
    z.extend_from_slice(&0u32.to_le_bytes()); // time + date
    z.extend_from_slice(&0u32.to_le_bytes()); // crc (reader does not check)
    z.extend_from_slice(&2u32.to_le_bytes()); // compressed size
    z.extend_from_slice(&2u32.to_le_bytes()); // original size
    z.extend_from_slice(&5u16.to_le_bytes()); // name length
    z.extend_from_slice(&0u16.to_le_bytes()); // extra length
    z.extend_from_slice(b"a.txt");
    // "hi" encrypted with KEY_ENTRIES at start 0: h+0x00, i+0x0e.
    z.extend_from_slice(&[b'h', b'i' + 0x0e]);
    let cd_offset = z.len() as u32;
    // Central directory entry.
    z.extend_from_slice(b"PK\x01\x02");
    z.extend_from_slice(&20u16.to_le_bytes()); // version made by
    z.extend_from_slice(&20u16.to_le_bytes()); // version needed
    z.extend_from_slice(&0u16.to_le_bytes()); // flags
    z.extend_from_slice(&0u16.to_le_bytes()); // method
    z.extend_from_slice(&0u32.to_le_bytes()); // time + date
    z.extend_from_slice(&0u32.to_le_bytes()); // crc
    z.extend_from_slice(&2u32.to_le_bytes());
    z.extend_from_slice(&2u32.to_le_bytes());
    z.extend_from_slice(&5u16.to_le_bytes()); // name length
    z.extend_from_slice(&0u16.to_le_bytes()); // extra
    z.extend_from_slice(&0u16.to_le_bytes()); // comment
    z.extend_from_slice(&0u16.to_le_bytes()); // disk
    z.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
    z.extend_from_slice(&0u32.to_le_bytes()); // external attrs
    z.extend_from_slice(&0u32.to_le_bytes()); // local header offset
    z.extend_from_slice(b"a.txt");
    let cd_size = z.len() as u32 - cd_offset;
    // End of central directory.
    z.extend_from_slice(b"PK\x05\x06");
    z.extend_from_slice(&0u16.to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());
    z.extend_from_slice(&1u16.to_le_bytes());
    z.extend_from_slice(&1u16.to_le_bytes());
    z.extend_from_slice(&cd_size.to_le_bytes());
    z.extend_from_slice(&cd_offset.to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());
    z
}

/// Build a valid synthetic pack with the given stored entries
/// (name, plaintext). Returns the pack bytes.
fn build_pack(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let zip = mini_zip();
    // Header up to the zip-length field, so zip_start is known.
    let mut head = Vec::new();
    head.extend_from_slice(b"BKNPAK");
    head.extend_from_slice(&1u16.to_be_bytes());
    head.extend_from_slice(&0u64.to_le_bytes()); // table offset, patched below
    head.push(1u8); // title length
    head.push(b'T');
    head.extend_from_slice(&100u32.to_le_bytes()); // verify code
    head.push(16u8);
    head.extend_from_slice(&md5::md5(&2525u32.wrapping_add(100).to_le_bytes()));
    head.extend_from_slice(&(zip.len() as u64).to_le_bytes());
    let zip_start = head.len();
    let stored_zip = encrypt(&zip[8..], &rbpack::KEY_ZIP, zip_start as u64);
    let table_offset = zip_start + stored_zip.len();
    head[8..16].copy_from_slice(&(table_offset as u64 - 16).to_le_bytes());

    let mut table = Vec::new();
    table.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    let mut payloads = Vec::new();
    for (name, plain) in entries {
        let name_start = table_offset + table.len() + 1; // +1 for the length byte
        let ciphered = encrypt(name.as_bytes(), &rbpack::KEY_ENTRIES, name_start as u64);
        table.push(name.len() as u8);
        table.extend_from_slice(&ciphered);
        table.extend_from_slice(&(plain.len() as u64).to_le_bytes());
        table.extend_from_slice(&(plain.len() as u64).to_le_bytes());
        payloads.extend_from_slice(&encrypt(plain, &rbpack::KEY_ENTRIES, 0));
    }

    let mut out = head;
    out.extend_from_slice(&stored_zip);
    out.extend_from_slice(&table);
    out.extend_from_slice(&payloads);
    out
}

#[test]
fn synthetic_pack_loads_and_decodes() {
    let bytes = build_pack(&[("x.bin", b"abc"), ("y.bin", b"defg")]);
    let pack = rbpack::Pack::load(&bytes).expect("synthetic pack loads");
    assert_eq!(pack.title, "T");
    assert_eq!(pack.entries.len(), 2);
    assert_eq!(pack.zip_payload("a.txt").expect("zip member"), b"hi");
    let first = pack
        .entry_payload(&bytes, &pack.entries[0])
        .expect("entry 0");
    assert_eq!(first, b"abc");
    let second = pack
        .entry_payload(&bytes, &pack.entries[1])
        .expect("entry 1");
    assert_eq!(second, b"defg");
}

#[test]
fn bad_magic_refused() {
    let mut bytes = build_pack(&[]);
    bytes[0] = b'X';
    assert!(matches!(
        rbpack::Pack::load(&bytes),
        Err(PackError::BadMagic)
    ));
}

#[test]
fn unsupported_version_refused() {
    let mut bytes = build_pack(&[]);
    bytes[6] = 0;
    bytes[7] = 2;
    assert!(matches!(
        rbpack::Pack::load(&bytes),
        Err(PackError::UnsupportedVersion(2))
    ));
}

#[test]
fn verify_mismatch_refused() {
    let mut bytes = build_pack(&[]);
    // Corrupt one digest byte (digest follows title "T": offset 23).
    bytes[24] ^= 0xff;
    assert!(matches!(
        rbpack::Pack::load(&bytes),
        Err(PackError::VerifyMismatch)
    ));
}

#[test]
fn truncated_table_refused() {
    let bytes = build_pack(&[("x.bin", b"abc")]);
    let cut = &bytes[..bytes.len() - 20];
    assert!(matches!(
        rbpack::Pack::load(cut),
        Err(PackError::Truncated(_))
    ));
}

#[test]
fn unreconciled_walk_refused() {
    let mut bytes = build_pack(&[("x.bin", b"abc")]);
    // Append a stray byte: the walk no longer reconciles.
    bytes.push(0);
    assert!(matches!(
        rbpack::Pack::load(&bytes),
        Err(PackError::ReconciliationFailed { .. })
    ));
}

#[test]
fn zip_region_mismatch_refused() {
    let mut bytes = build_pack(&[]);
    // Inflate the zip-length field by 16 (it sits right before the
    // zip body; locate it via the known header layout).
    let zip_len_at = 6 + 2 + 8 + 1 + 1 + 4 + 1 + 16;
    let cur = u64::from_le_bytes(bytes[zip_len_at..zip_len_at + 8].try_into().unwrap());
    bytes[zip_len_at..zip_len_at + 8].copy_from_slice(&(cur + 16).to_le_bytes());
    assert!(matches!(
        rbpack::Pack::load(&bytes),
        Err(PackError::ZipRegionMismatch)
    ));
}

#[test]
fn rbr_bad_magic_refused() {
    assert_eq!(rbr::walk(b"NOPE....").err(), Some(RbrError::BadMagic));
}

#[test]
fn rbr_chunk_overrun_refused() {
    let mut data = b"YUKAR".to_vec();
    data.extend_from_slice(&1000i32.to_le_bytes()); // payload length
    data.extend_from_slice(&1i16.to_le_bytes()); // signature
    data.extend_from_slice(&[0u8; 4]); // far less than 1000 bytes
    assert_eq!(rbr::walk(&data).err(), Some(RbrError::ChunkOverrun));
}

#[test]
fn attr_unterminated_refused() {
    let mut r = rbr::Reader::new(&[1u8]);
    assert_eq!(
        rbr::attr_list(&mut r).err(),
        Some(RbrError::AttrUnterminated)
    );
}

#[test]
fn attr_unknown_type_refused() {
    let mut r = rbr::Reader::new(&[99u8, 0u8]);
    assert_eq!(
        rbr::attr_list(&mut r).err(),
        Some(RbrError::UnknownAttrType(99))
    );
}

#[test]
fn attr_string_overrun_refused() {
    // Tag 3 (STRING), terminator, then a length byte claiming 127
    // bytes with nothing after it.
    let mut r = rbr::Reader::new(&[3u8, 0u8, 0x7fu8]);
    assert!(matches!(
        rbr::attr_list(&mut r),
        Err(RbrError::Truncated(_))
    ));
}

#[test]
fn script_huge_count_refused() {
    let mut payload = vec![0u8; 16]; // guid
    payload.extend_from_slice(&[0u8, 0u8, 0u8]); // name, tags, category (empty)
    payload.extend_from_slice(&1i32.to_le_bytes()); // trigger
    payload.extend_from_slice(&i32::MAX.to_le_bytes()); // command count
    assert_eq!(
        rbr::script(&payload).err(),
        Some(RbrError::CountTooLarge("script commands"))
    );
}

#[test]
fn inflate_rejects_garbage() {
    assert!(inflate::unzlib(b"\x78\x9cgarbagegarbage", 1024).is_err());
    assert!(inflate::inflate(b"\xff\xff\xff\xff", 1024).is_err());
}

#[test]
fn inflate_zlib_vector() {
    // zlib.compress(b"hello bakin, hello yukar", 9), produced by
    // Python's zlib on the specimen machine.
    let vector: [u8; 28] = [
        0x78, 0xda, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0x48, 0x4a, 0xcc, 0xce, 0xcc, 0xd3, 0x51,
        0xc8, 0x00, 0x73, 0x2a, 0x4b, 0xb3, 0x13, 0x8b, 0x00, 0x6e, 0x0c, 0x08, 0xe6,
    ];
    let out = inflate::unzlib(&vector, 1024).expect("vector decodes");
    assert_eq!(out, b"hello bakin, hello yukar");
}
