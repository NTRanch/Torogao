//! Unit + adversarial tests (the pgmmv.rs precedent shape).
//! The real-title gates (decrypt byte-identity against fathom's
//! golden outputs, census reconciliation, the play checkpoint)
//! run against the corpus title on primo; they are not unit tests.

use crate::pgmmv::*;

fn hex(b: &[u8]) -> String {
    b.iter().map(|v| format!("{v:02x}")).collect()
}

#[test]
fn twofish_zero_vectors() {
    // Published zero-key / zero-block vectors (the Twofish paper's
    // appendix values, as verified against libgcrypt by the estate).
    let tf = Twofish::new(&[0u8; 16]).expect("128-bit key");
    assert_eq!(
        hex(&tf.encrypt_block(&[0u8; 16])),
        "9f589f5cf6122c32b6bfec2f2ae8c35a"
    );
    let tf = Twofish::new(&[0u8; 32]).expect("256-bit key");
    assert_eq!(
        hex(&tf.encrypt_block(&[0u8; 16])),
        "57ff739d4dc92c1bd7fc01700cc8216f"
    );
    for n in [16usize, 24, 32] {
        let tf = Twofish::new(&vec![0u8; n]).expect("key");
        let ct = tf.encrypt_block(&[0u8; 16]);
        assert_eq!(tf.decrypt_block(&ct), [0u8; 16], "roundtrip {n}");
    }
}

#[test]
fn twofish_odd_key_roundtrip() {
    // PGMMV subkeys are odd lengths (17, 23, ...): must roundtrip.
    let key: Vec<u8> = (0..23u8).collect();
    let tf = Twofish::new(&key).expect("23-byte key");
    let pt = *b"hello twofish!!!";
    let ct = tf.encrypt_block(&pt);
    assert_ne!(ct, pt);
    assert_eq!(tf.decrypt_block(&ct), pt);
}

#[test]
fn twofish_key_too_long_refused() {
    assert!(matches!(
        Twofish::new(&[0u8; 33]),
        Err(EncError::KeyTooLong(33))
    ));
    assert!(matches!(Twofish::new(&[]), Err(EncError::KeyTooLong(0))));
}

/// Weakfish encryption (the inverse permutation), for round-trip
/// tests: swap halves back, then invert the group rotations.
fn weakfish_encrypt_block(block: &[u8; 16]) -> [u8; 16] {
    fn rol(bs: &[u8], n: usize) -> [u8; 4] {
        let mut o = [0u8; 4];
        for i in 0..4 {
            o[i] = bs[(i + n) % 4];
        }
        o
    }
    fn ror(bs: &[u8], n: usize) -> [u8; 4] {
        let mut o = [0u8; 4];
        for i in 0..4 {
            o[i] = bs[(i + 4 - n) % 4];
        }
        o
    }
    let mut joined = [0u8; 16];
    joined[..8].copy_from_slice(&block[8..]);
    joined[8..].copy_from_slice(&block[..8]);
    let a = rol(&joined[0..4], 1);
    let b = ror(&joined[4..8], 1);
    let c = rol(&joined[8..12], 1);
    let d = ror(&joined[12..16], 1);
    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&a);
    out[4..8].copy_from_slice(&b);
    out[8..12].copy_from_slice(&c);
    out[12..16].copy_from_slice(&d);
    out
}

#[test]
fn weakfish_block_roundtrip() {
    let blk: [u8; 16] = [
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE,
        0xFF,
    ];
    assert_eq!(weakfish_decrypt_block(&weakfish_encrypt_block(&blk)), blk);
}

#[test]
fn unwrap_roundtrip() {
    // Build a wrapped key: operative key + NUL padding, Weakfish-CBC
    // encrypted under the fixed IV; unwrap must return the key.
    let operative = b"yagiri-like-key-23bytes";
    let mut padded = operative.to_vec();
    while padded.len() % 16 != 0 {
        padded.push(0);
    }
    let mut stored = Vec::new();
    let mut prev = IV;
    for chunk in padded.as_chunks::<16>().0 {
        let x: [u8; 16] = std::array::from_fn(|i| chunk[i] ^ prev[i]);
        let enc = weakfish_encrypt_block(&x);
        stored.extend_from_slice(&enc);
        prev = enc;
    }
    assert_eq!(unwrap_key(&stored).expect("unwrap"), operative.to_vec());
}

#[test]
fn unwrap_rejects_bad_lengths() {
    assert!(unwrap_key(&[]).is_err());
    assert!(unwrap_key(&[0u8; 15]).is_err());
    assert!(unwrap_key(&[0u8; 17]).is_err());
}

#[test]
fn resource_adversarial_framing() {
    let key = b"short"; // <= 8 bytes: Weakfish path
    // bad magic is carried, not decrypted
    assert_eq!(
        decrypt_resource(key, b"plain text").expect("carry"),
        b"plain text"
    );
    // header only, no body: padding count beyond body
    assert!(decrypt_resource(key, b"enc\x05").is_err());
    // body not a multiple of 16
    assert!(decrypt_resource(key, b"enc\x00abcdefghij").is_err());
    // padding count larger than the body
    let mut framed = b"enc".to_vec();
    framed.push(200);
    framed.extend_from_slice(&[0u8; 16]);
    assert!(decrypt_resource(key, &framed).is_err());
}

#[test]
fn resource_weakfish_roundtrip() {
    let key = b"eight888";
    let plain = b"{\"hello\":\"world\"}"; // 18 bytes -> pad 14
    let pad = 16 - plain.len() % 16;
    let mut body_pt = plain.to_vec();
    body_pt.extend(std::iter::repeat_n(0u8, pad));
    let mut ct = Vec::new();
    let mut prev = IV;
    for chunk in body_pt.as_chunks::<16>().0 {
        let x: [u8; 16] = std::array::from_fn(|i| chunk[i] ^ prev[i]);
        let enc = weakfish_encrypt_block(&x);
        ct.extend_from_slice(&enc);
        prev = enc;
    }
    let mut framed = b"enc".to_vec();
    framed.push(pad as u8);
    framed.extend_from_slice(&ct);
    assert_eq!(
        decrypt_resource(key, &framed).expect("decrypt"),
        plain.to_vec()
    );
}

#[test]
fn b64_roundtrip_and_refusals() {
    assert_eq!(
        crate::b64_decode("aGVsbG8=").expect("decode"),
        b"hello".to_vec()
    );
    assert!(crate::b64_decode("aGVsbG8").is_err()); // length not a multiple of 4
    assert!(crate::b64_decode("aG!sbG8=").is_err()); // bad byte
    assert!(crate::b64_decode("").is_err());
}
