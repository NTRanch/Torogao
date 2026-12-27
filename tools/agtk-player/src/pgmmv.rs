//! PGMMV / AGTK `enc` resource decryption (G-T14, 2026-12-27).
//!
//! Scheme of record (estate skill
//! `ai-mcp-mcp-skill-over-mcp-async-decrypt-fathom-pgmmv` + fathom's
//! `pgmmv_enc.rs`, verified firsthand against fathom's tool outputs
//! on revenge_of_yagiri and Agnietta):
//!
//! - `Resources/data/info.json` carries a base64 `key`: the operative
//!   key *wrapped* by CBC decryption under Weakfish (a fixed keyless
//!   rotate permutation) with the fixed IV below. The operative key
//!   is the unwrapped byte string with trailing NUL bytes stripped
//!   (other trailing bytes, e.g. a space, are significant).
//! - Each resource file is `enc` + one padding-count byte +
//!   ciphertext in 16-byte CBC blocks. Plaintext length =
//!   file size - 4 - pad byte.
//! - Operative key <= 8 bytes: resources decrypt by Weakfish-CBC.
//!   Longer keys: Twofish-CBC with a per-file subkey made by XOR-ing
//!   the plaintext length (little-endian, trailing zero bytes
//!   dropped) into the key prefix, replacing any resulting 0x00 byte
//!   with 0x01.
//!
//! Weakfish below follows the construction of record. Twofish is
//! implemented from the public specification (Schneier et al.,
//! "The Twofish Encryption Algorithm", 1998): the q permutations are
//! generated from the defining nibble tables exactly as in Brian
//! Gladman's public implementation (1999, free-distribution terms),
//! and the cipher is pinned by the published zero-key vectors in the
//! tests and by byte-identity against fathom's golden outputs on a
//! real title. Fathom's code is not copied (engine separation).

/// Fixed IV for both the key unwrap and resource CBC.
pub const IV: [u8; 16] = [
    0xA0, 0x47, 0xE9, 0x3D, 0x23, 0x0A, 0x4C, 0x62, 0xA7, 0x44, 0xB1, 0xA4, 0xEE, 0x85, 0x7F, 0xBA,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncError {
    /// Framing is structurally impossible (misaligned body, padding
    /// count beyond the plaintext, empty wrapped key, ...).
    BadFraming(String),
    /// Operative key exceeds what Twofish accepts (32 bytes).
    KeyTooLong(usize),
}

impl std::fmt::Display for EncError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EncError::BadFraming(m) => write!(f, "bad `enc` framing: {m}"),
            EncError::KeyTooLong(n) => write!(f, "operative key too long: {n} bytes"),
        }
    }
}
impl std::error::Error for EncError {}

// ---------------------------------------------------------------- Weakfish

fn rol4(bs: &[u8], n: usize) -> [u8; 4] {
    let mut o = [0u8; 4];
    for i in 0..4 {
        o[i] = bs[(i + n) % 4];
    }
    o
}
fn ror4(bs: &[u8], n: usize) -> [u8; 4] {
    let mut o = [0u8; 4];
    for i in 0..4 {
        o[i] = bs[(i + 4 - n) % 4];
    }
    o
}

/// One Weakfish block decryption (the fixed keyless permutation):
/// groups 0/2 rotate right by one byte, groups 1/3 rotate left by
/// one byte, then the block's halves are swapped.
pub fn weakfish_decrypt_block(block: &[u8; 16]) -> [u8; 16] {
    let a = ror4(&block[0..4], 1);
    let b = rol4(&block[4..8], 1);
    let c = ror4(&block[8..12], 1);
    let d = rol4(&block[12..16], 1);
    let joined: [u8; 16] = [
        a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3], c[0], c[1], c[2], c[3], d[0], d[1], d[2],
        d[3],
    ];
    let mut out = [0u8; 16];
    out[..8].copy_from_slice(&joined[8..]);
    out[8..].copy_from_slice(&joined[..8]);
    out
}

fn cbc_dec<F: Fn(&[u8; 16]) -> [u8; 16]>(data: &[u8], dec: F) -> Vec<u8> {
    debug_assert!(data.len() % 16 == 0);
    let mut out = Vec::with_capacity(data.len());
    let mut prev: [u8; 16] = IV;
    for chunk in data.as_chunks::<16>().0 {
        let blk: &[u8; 16] = chunk;
        let d = dec(blk);
        for i in 0..16 {
            out.push(d[i] ^ prev[i]);
        }
        prev = *blk;
    }
    out
}

/// Unwrap the operative key from the base64-decoded `info.json`
/// key bytes: Weakfish-CBC under the fixed IV, trailing NULs off.
pub fn unwrap_key(stored: &[u8]) -> Result<Vec<u8>, EncError> {
    if stored.is_empty() || stored.len() % 16 != 0 {
        return Err(EncError::BadFraming(format!(
            "wrapped key length {} is not a positive multiple of 16",
            stored.len()
        )));
    }
    let raw = cbc_dec(stored, weakfish_decrypt_block);
    let mut end = raw.len();
    while end > 0 && raw[end - 1] == 0 {
        end -= 1;
    }
    Ok(raw[..end].to_vec())
}

// ---------------------------------------------------------------- Twofish

const QT0: [[u8; 16]; 2] = [
    [8, 1, 7, 13, 6, 15, 3, 2, 0, 11, 5, 9, 14, 12, 10, 4],
    [2, 8, 11, 13, 15, 7, 6, 14, 3, 1, 9, 4, 0, 10, 12, 5],
];
const QT1: [[u8; 16]; 2] = [
    [14, 12, 11, 8, 1, 2, 3, 5, 15, 4, 10, 6, 7, 0, 9, 13],
    [1, 14, 2, 11, 4, 12, 3, 7, 6, 13, 10, 5, 15, 9, 0, 8],
];
const QT2: [[u8; 16]; 2] = [
    [11, 10, 5, 14, 6, 13, 9, 0, 12, 8, 15, 3, 2, 4, 7, 1],
    [4, 12, 7, 5, 1, 6, 9, 10, 0, 14, 13, 8, 2, 11, 3, 15],
];
const QT3: [[u8; 16]; 2] = [
    [13, 7, 15, 4, 1, 2, 6, 14, 9, 11, 3, 0, 8, 5, 12, 10],
    [11, 9, 5, 1, 12, 3, 13, 14, 6, 4, 7, 15, 2, 0, 8, 10],
];
const ROR4: [u8; 16] = [0, 8, 1, 9, 2, 10, 3, 11, 4, 12, 5, 13, 6, 14, 7, 15];
const ASHX: [u8; 16] = [0, 9, 2, 11, 4, 13, 6, 15, 8, 1, 10, 3, 12, 5, 14, 7];

fn qp(n: usize, x: u8) -> u8 {
    let (a0, b0) = (x >> 4, x & 15);
    let a1 = a0 ^ b0;
    let b1 = ROR4[b0 as usize] ^ ASHX[a0 as usize];
    let a2 = QT0[n][a1 as usize];
    let b2 = QT1[n][b1 as usize];
    let a3 = a2 ^ b2;
    let b3 = ROR4[b2 as usize] ^ ASHX[a2 as usize];
    let a4 = QT2[n][a3 as usize];
    let b4 = QT3[n][b3 as usize];
    (b4 << 4) | a4
}

/// GF(2^8) multiplication in the MDS field (primitive polynomial
/// 0x169), used by the ffm_5b / ffm_ef coefficient maps.
fn f5b(x: u8) -> u8 {
    const GM: u16 = 0x169;
    const TAB: [u16; 4] = [0, GM >> 2, GM >> 1, (GM >> 1) ^ (GM >> 2)];
    x ^ (x >> 2) ^ (TAB[(x & 3) as usize] as u8)
}
fn fef(x: u8) -> u8 {
    const GM: u16 = 0x169;
    const TAB: [u16; 4] = [0, (GM >> 1) ^ (GM >> 2), GM >> 1, GM >> 2];
    x ^ (x >> 1) ^ (x >> 2) ^ (TAB[(x & 3) as usize] as u8)
}

/// GF(2^8) multiplication in the RS field (primitive polynomial
/// 0x14d).
fn gf_mul_rs(mut a: u8, mut b: u8) -> u8 {
    let mut r = 0u8;
    while b != 0 {
        if b & 1 != 0 {
            r ^= a;
        }
        a = if a & 0x80 != 0 {
            (((a as u16) << 1) ^ 0x14d) as u8
        } else {
            a << 1
        };
        b >>= 1;
    }
    r
}

const RS: [[u8; 8]; 4] = [
    [0x01, 0xA4, 0x55, 0x87, 0x5A, 0x58, 0xDB, 0x9E],
    [0xA4, 0x56, 0x82, 0xF3, 0x1E, 0xC6, 0x68, 0xE5],
    [0x02, 0xA1, 0xFC, 0xC1, 0x47, 0xAE, 0x3D, 0x19],
    [0xA4, 0x55, 0x87, 0x5A, 0x58, 0xDB, 0x9E, 0x03],
];

fn rs_word(me: u32, mo: u32) -> u32 {
    let mut input = [0u8; 8];
    input[..4].copy_from_slice(&me.to_le_bytes());
    input[4..].copy_from_slice(&mo.to_le_bytes());
    let mut out = [0u8; 4];
    for (r, row) in RS.iter().enumerate() {
        let mut v = 0u8;
        for c in 0..8 {
            v ^= gf_mul_rs(row[c], input[c]);
        }
        out[r] = v;
    }
    u32::from_le_bytes(out)
}

pub struct Twofish {
    q: [[u8; 256]; 2],
    mt: [[u32; 256]; 4],
    s: Vec<u32>,
    subkeys: [u32; 40],
    k: usize,
}

impl Twofish {
    /// Key schedule. Keys of any length up to 32 bytes are zero-
    /// padded to a multiple of 8 (k = 2, 3, or 4 word pairs), as the
    /// reference construction does; PGMMV subkeys are odd lengths.
    pub fn new(key: &[u8]) -> Result<Twofish, EncError> {
        if key.is_empty() || key.len() > 32 {
            return Err(EncError::KeyTooLong(key.len()));
        }
        let mut padded = key.to_vec();
        while padded.len() % 8 != 0 {
            padded.push(0);
        }
        let k = padded.len() / 8;
        let mut q = [[0u8; 256]; 2];
        for (n, row) in q.iter_mut().enumerate() {
            for (i, cell) in row.iter_mut().enumerate() {
                *cell = qp(n, i as u8);
            }
        }
        let mut mt = [[0u32; 256]; 4];
        for i in 0..256 {
            let v = q[1][i];
            let (a, b) = (f5b(v), fef(v));
            mt[0][i] = (v as u32) | (a as u32) << 8 | (b as u32) << 16 | (b as u32) << 24;
            mt[2][i] = (a as u32) | (b as u32) << 8 | (v as u32) << 16 | (b as u32) << 24;
            let v = q[0][i];
            let (a, b) = (f5b(v), fef(v));
            mt[1][i] = (b as u32) | (b as u32) << 8 | (a as u32) << 16 | (v as u32) << 24;
            mt[3][i] = (a as u32) | (v as u32) << 8 | (b as u32) << 16 | (a as u32) << 24;
        }
        let mut me = vec![0u32; k];
        let mut mo = vec![0u32; k];
        let mut s = vec![0u32; k];
        for i in 0..k {
            me[i] = u32::from_le_bytes(padded[8 * i..8 * i + 4].try_into().expect("4 bytes"));
            mo[i] = u32::from_le_bytes(padded[8 * i + 4..8 * i + 8].try_into().expect("4 bytes"));
            s[k - 1 - i] = rs_word(me[i], mo[i]);
        }
        let mut tf = Twofish {
            q,
            mt,
            s,
            subkeys: [0; 40],
            k,
        };
        let mut subkeys = [0u32; 40];
        for i in (0..40).step_by(2) {
            let a = tf.h(0x01010101u32.wrapping_mul(i as u32), &me);
            let b = tf
                .h(0x01010101u32.wrapping_mul((i + 1) as u32), &mo)
                .rotate_left(8);
            subkeys[i] = a.wrapping_add(b);
            subkeys[i + 1] = a.wrapping_add(b.wrapping_mul(2)).rotate_left(9);
        }
        tf.subkeys = subkeys;
        Ok(tf)
    }

    fn h(&self, x: u32, key: &[u32]) -> u32 {
        let k = self.k;
        let byte = |w: u32, n: usize| ((w >> (8 * n)) & 0xFF) as u8;
        let mut b = [byte(x, 0), byte(x, 1), byte(x, 2), byte(x, 3)];
        if k == 4 {
            b = [
                self.q[1][b[0] as usize] ^ byte(key[3], 0),
                self.q[0][b[1] as usize] ^ byte(key[3], 1),
                self.q[0][b[2] as usize] ^ byte(key[3], 2),
                self.q[1][b[3] as usize] ^ byte(key[3], 3),
            ];
        }
        if k >= 3 {
            b = [
                self.q[1][b[0] as usize] ^ byte(key[2], 0),
                self.q[1][b[1] as usize] ^ byte(key[2], 1),
                self.q[0][b[2] as usize] ^ byte(key[2], 2),
                self.q[0][b[3] as usize] ^ byte(key[2], 3),
            ];
        }
        b = [
            self.q[0][(self.q[0][b[0] as usize] ^ byte(key[1], 0)) as usize] ^ byte(key[0], 0),
            self.q[0][(self.q[1][b[1] as usize] ^ byte(key[1], 1)) as usize] ^ byte(key[0], 1),
            self.q[1][(self.q[0][b[2] as usize] ^ byte(key[1], 2)) as usize] ^ byte(key[0], 2),
            self.q[1][(self.q[1][b[3] as usize] ^ byte(key[1], 3)) as usize] ^ byte(key[0], 3),
        ];
        self.mt[0][b[0] as usize]
            ^ self.mt[1][b[1] as usize]
            ^ self.mt[2][b[2] as usize]
            ^ self.mt[3][b[3] as usize]
    }

    fn g(&self, x: u32) -> u32 {
        self.h(x, &self.s)
    }

    /// The cipher pair's encrypt half: the player only decrypts,
    /// but the construction is kept whole and pinned by the
    /// zero-vector tests.
    #[allow(dead_code)]
    pub fn encrypt_block(&self, blk: &[u8; 16]) -> [u8; 16] {
        let mut r = [0u32; 4];
        for i in 0..4 {
            r[i] = u32::from_le_bytes(blk[4 * i..4 * i + 4].try_into().expect("4 bytes"))
                ^ self.subkeys[i];
        }
        for rd in 0..16 {
            let t0 = self.g(r[0]);
            let t1 = self.g(r[1].rotate_left(8));
            let f0 = t0.wrapping_add(t1).wrapping_add(self.subkeys[2 * rd + 8]);
            let f1 = t0
                .wrapping_add(t1.wrapping_mul(2))
                .wrapping_add(self.subkeys[2 * rd + 9]);
            let r2 = (r[2] ^ f0).rotate_right(1);
            let r3 = r[3].rotate_left(1) ^ f1;
            r = [r2, r3, r[0], r[1]];
        }
        r = [r[2], r[3], r[0], r[1]];
        let mut out = [0u8; 16];
        for i in 0..4 {
            out[4 * i..4 * i + 4].copy_from_slice(&(r[i] ^ self.subkeys[i + 4]).to_le_bytes());
        }
        out
    }

    pub fn decrypt_block(&self, blk: &[u8; 16]) -> [u8; 16] {
        let mut r = [0u32; 4];
        for i in 0..4 {
            r[i] = u32::from_le_bytes(blk[4 * i..4 * i + 4].try_into().expect("4 bytes"))
                ^ self.subkeys[i + 4];
        }
        r = [r[2], r[3], r[0], r[1]];
        for rd in (0..16).rev() {
            let t0 = self.g(r[2]);
            let t1 = self.g(r[3].rotate_left(8));
            let f0 = t0.wrapping_add(t1).wrapping_add(self.subkeys[2 * rd + 8]);
            let f1 = t0
                .wrapping_add(t1.wrapping_mul(2))
                .wrapping_add(self.subkeys[2 * rd + 9]);
            let s2 = r[0].rotate_left(1) ^ f0;
            let s3 = (r[1] ^ f1).rotate_right(1);
            r = [r[2], r[3], s2, s3];
        }
        let mut out = [0u8; 16];
        for i in 0..4 {
            out[4 * i..4 * i + 4].copy_from_slice(&(r[i] ^ self.subkeys[i]).to_le_bytes());
        }
        out
    }
}

/// Per-file Twofish subkey: XOR the plaintext length (little-
/// endian, trailing zero bytes dropped) into the key prefix; any
/// resulting 0x00 byte becomes 0x01.
fn subkey(key: &[u8], plen: usize) -> Vec<u8> {
    let le = (plen as u64).to_le_bytes();
    let mut n = le.len();
    while n > 0 && le[n - 1] == 0 {
        n -= 1;
    }
    let mut sub = key.to_vec();
    for i in 0..n {
        sub[i] ^= le[i];
        if sub[i] == 0 {
            sub[i] = 1;
        }
    }
    sub
}

/// Decrypt one `enc`-framed resource under the operative key.
/// Input without the framing is returned unchanged (carried, as
/// fathom's tool carries plaintext resources).
pub fn decrypt_resource(opkey: &[u8], data: &[u8]) -> Result<Vec<u8>, EncError> {
    if !data.starts_with(b"enc") {
        return Ok(data.to_vec());
    }
    if data.len() < 4 {
        return Err(EncError::BadFraming(
            "shorter than the 4-byte header".into(),
        ));
    }
    let pad = data[3] as usize;
    let body = &data[4..];
    if body.len() % 16 != 0 {
        return Err(EncError::BadFraming(format!(
            "ciphertext body {} is not a multiple of 16",
            body.len()
        )));
    }
    if pad > body.len() {
        return Err(EncError::BadFraming(format!(
            "padding count {pad} exceeds body {}",
            body.len()
        )));
    }
    let plen = body.len() - pad;
    let mut pt = if opkey.len() <= 8 {
        cbc_dec(body, weakfish_decrypt_block)
    } else {
        let tf = Twofish::new(&subkey(opkey, plen))?;
        cbc_dec(body, |b| tf.decrypt_block(b))
    };
    pt.truncate(plen);
    Ok(pt)
}
