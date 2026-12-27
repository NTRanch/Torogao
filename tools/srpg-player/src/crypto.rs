//! MD5 (RFC 1321), RC4, and RC2 (RFC 2268) — clean-room,
//! std-only, written from the RFCs for the SRPG Studio container
//! layer. Pinned by the RFC test vectors and by the Dominant Tale
//! seat's ground-truth vectors (`work/crypto-vectors.json`,
//! generated with PyCryptodome during the title's RE) in tests.rs.

// ---------------------------------------------------------------- MD5

const MD5_S: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9,
    14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15,
    21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

const MD5_K: [u32; 64] = [
    0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
    0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
    0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
    0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
    0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
    0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
    0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
    0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
];

pub fn md5(data: &[u8]) -> [u8; 16] {
    let mut a0: u32 = 0x67452301;
    let mut b0: u32 = 0xefcdab89;
    let mut c0: u32 = 0x98badcfe;
    let mut d0: u32 = 0x10325476;
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut m = [0u32; 16];
        for (i, w) in chunk.chunks_exact(4).enumerate() {
            m[i] = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let tmp = f.wrapping_add(a).wrapping_add(MD5_K[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(tmp.rotate_left(MD5_S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..16].copy_from_slice(&d0.to_le_bytes());
    out
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// ---------------------------------------------------------------- RC4

pub fn rc4(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut s: [u8; 256] = std::array::from_fn(|i| i as u8);
    let mut j = 0usize;
    for i in 0..256 {
        j = (j + s[i] as usize + key[i % key.len()] as usize) % 256;
        s.swap(i, j);
    }
    let mut out = Vec::with_capacity(data.len());
    let (mut i, mut j) = (0usize, 0usize);
    for &b in data {
        i = (i + 1) % 256;
        j = (j + s[i] as usize) % 256;
        s.swap(i, j);
        out.push(b ^ s[(s[i] as usize + s[j] as usize) % 256]);
    }
    out
}

// ---------------------------------------------------------------- RC2

const PI: [u8; 256] = [
    0xD9, 0x78, 0xF9, 0xC4, 0x19, 0xDD, 0xB5, 0xED, 0x28, 0xE9, 0xFD, 0x79, 0x4A, 0xA0, 0xD8, 0x9D,
    0xC6, 0x7E, 0x37, 0x83, 0x2B, 0x76, 0x53, 0x8E, 0x62, 0x4C, 0x64, 0x88, 0x44, 0x8B, 0xFB, 0xA2,
    0x17, 0x9A, 0x59, 0xF5, 0x87, 0xB3, 0x4F, 0x13, 0x61, 0x45, 0x6D, 0x8D, 0x09, 0x81, 0x7D, 0x32,
    0xBD, 0x8F, 0x40, 0xEB, 0x86, 0xB7, 0x7B, 0x0B, 0xF0, 0x95, 0x21, 0x22, 0x5C, 0x6B, 0x4E, 0x82,
    0x54, 0xD6, 0x65, 0x93, 0xCE, 0x60, 0xB2, 0x1C, 0x73, 0x56, 0xC0, 0x14, 0xA7, 0x8C, 0xF1, 0xDC,
    0x12, 0x75, 0xCA, 0x1F, 0x3B, 0xBE, 0xE4, 0xD1, 0x42, 0x3D, 0xD4, 0x30, 0xA3, 0x3C, 0xB6, 0x26,
    0x6F, 0xBF, 0x0E, 0xDA, 0x46, 0x69, 0x07, 0x57, 0x27, 0xF2, 0x1D, 0x9B, 0xBC, 0x94, 0x43, 0x03,
    0xF8, 0x11, 0xC7, 0xF6, 0x90, 0xEF, 0x3E, 0xE7, 0x06, 0xC3, 0xD5, 0x2F, 0xC8, 0x66, 0x1E, 0xD7,
    0x08, 0xE8, 0xEA, 0xDE, 0x80, 0x52, 0xEE, 0xF7, 0x84, 0xAA, 0x72, 0xAC, 0x35, 0x4D, 0x6A, 0x2A,
    0x96, 0x1A, 0xD2, 0x71, 0x5A, 0x15, 0x49, 0x74, 0x4B, 0x9F, 0xD0, 0x5E, 0x04, 0x18, 0xA4, 0xEC,
    0xC2, 0xE0, 0x41, 0x6E, 0x0F, 0x51, 0xCB, 0xCC, 0x24, 0x91, 0xAF, 0x50, 0xA1, 0xF4, 0x70, 0x39,
    0x99, 0x7C, 0x3A, 0x85, 0x23, 0xB8, 0xB4, 0x7A, 0xFC, 0x02, 0x36, 0x5B, 0x25, 0x55, 0x97, 0x31,
    0x2D, 0x5D, 0xFA, 0x98, 0xE3, 0x8A, 0x92, 0xAE, 0x05, 0xDF, 0x29, 0x10, 0x67, 0x6C, 0xBA, 0xC9,
    0xD3, 0x00, 0xE6, 0xCF, 0xE1, 0x9E, 0xA8, 0x2C, 0x63, 0x16, 0x01, 0x3F, 0x58, 0xE2, 0x89, 0xA9,
    0x0D, 0x38, 0x34, 0x1B, 0xAB, 0x33, 0xFF, 0xB0, 0xBB, 0x48, 0x0C, 0x5F, 0xB9, 0xB1, 0xCD, 0x2E,
    0xC5, 0xF3, 0xDB, 0x47, 0xE5, 0xA5, 0x9C, 0x77, 0x0A, 0xA6, 0x20, 0x68, 0xFE, 0x7F, 0xC1, 0xAD,
];

/// RC2 key expansion (RFC 2268 §2): 64 words from a variable-length
/// key at `eff_bits` effective key length.
pub fn rc2_expand(key: &[u8], eff_bits: u32) -> [u16; 64] {
    let t = key.len();
    let t8 = ((eff_bits + 7) / 8) as usize;
    let tm: u8 = if eff_bits % 8 == 0 {
        0xff
    } else {
        0xff >> (8 - (eff_bits % 8))
    };
    let mut l = [0u8; 128];
    l[..t].copy_from_slice(key);
    for i in t..128 {
        l[i] = PI[(l[i - 1] as usize + l[i - t] as usize) % 256];
    }
    l[128 - t8] = PI[(l[128 - t8] & tm) as usize];
    for i in (0..=127 - t8).rev() {
        l[i] = PI[(l[i + 1] ^ l[i + t8]) as usize];
    }
    let mut k = [0u16; 64];
    for i in 0..64 {
        k[i] = l[2 * i] as u16 | ((l[2 * i + 1] as u16) << 8);
    }
    k
}

const RC2_S: [u32; 4] = [1, 2, 3, 5];

fn words(block: &[u8]) -> [u16; 4] {
    std::array::from_fn(|i| u16::from_le_bytes([block[2 * i], block[2 * i + 1]]))
}

fn unwords(r: [u16; 4]) -> [u8; 8] {
    let mut out = [0u8; 8];
    for (i, w) in r.iter().enumerate() {
        out[2 * i..2 * i + 2].copy_from_slice(&w.to_le_bytes());
    }
    out
}

/// RC2 encryption of one 8-byte block (RFC 2268 §3.5: five mixing
/// rounds, a mashing round, six mixing rounds, a mashing round,
/// five mixing rounds).
pub fn rc2_encrypt_block(k: &[u16; 64], block: &[u8]) -> [u8; 8] {
    let mut r = words(block);
    let mut j = 0usize;
    fn mix(r: &mut [u16; 4], k: &[u16; 64], j: &mut usize, i: usize) {
        let comp = (r[(i + 3) % 4] & r[(i + 2) % 4]) | (!r[(i + 3) % 4] & r[(i + 1) % 4]);
        r[i] = (r[i].wrapping_add(k[*j]).wrapping_add(comp)).rotate_left(RC2_S[i]);
        *j += 1;
    }
    fn mash(r: &mut [u16; 4], k: &[u16; 64], i: usize) {
        r[i] = r[i].wrapping_add(k[(r[(i + 3) % 4] & 63) as usize]);
    }
    for _ in 0..5 {
        for i in 0..4 {
            mix(&mut r, k, &mut j, i);
        }
    }
    for i in 0..4 {
        mash(&mut r, k, i);
    }
    for _ in 0..6 {
        for i in 0..4 {
            mix(&mut r, k, &mut j, i);
        }
    }
    for i in 0..4 {
        mash(&mut r, k, i);
    }
    for _ in 0..5 {
        for i in 0..4 {
            mix(&mut r, k, &mut j, i);
        }
    }
    unwords(r)
}

/// RC2 decryption of one 8-byte block (RFC 2268 §4.5).
pub fn rc2_decrypt_block(k: &[u16; 64], block: &[u8]) -> [u8; 8] {
    let mut r = words(block);
    let mut j = 63i32;
    fn r_mix(r: &mut [u16; 4], k: &[u16; 64], j: &mut i32, i: usize) {
        r[i] = r[i].rotate_right(RC2_S[i]);
        let comp = (r[(i + 3) % 4] & r[(i + 2) % 4]) | (!r[(i + 3) % 4] & r[(i + 1) % 4]);
        r[i] = r[i].wrapping_sub(k[*j as usize]).wrapping_sub(comp);
        *j -= 1;
    }
    fn r_mash(r: &mut [u16; 4], k: &[u16; 64], i: usize) {
        r[i] = r[i].wrapping_sub(k[(r[(i + 3) % 4] & 63) as usize]);
    }
    for _ in 0..5 {
        for i in (0..4).rev() {
            r_mix(&mut r, k, &mut j, i);
        }
    }
    for i in (0..4).rev() {
        r_mash(&mut r, k, i);
    }
    for _ in 0..6 {
        for i in (0..4).rev() {
            r_mix(&mut r, k, &mut j, i);
        }
    }
    for i in (0..4).rev() {
        r_mash(&mut r, k, i);
    }
    for _ in 0..5 {
        for i in (0..4).rev() {
            r_mix(&mut r, k, &mut j, i);
        }
    }
    unwords(r)
}

/// RC2-CBC decryption with a zero IV. The input must be a whole
/// number of blocks.
pub fn rc2_cbc_decrypt(key: &[u8], eff_bits: u32, data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() % 8 != 0 {
        return Err(format!(
            "RC2-CBC input is {} bytes, not a whole number of 8-byte blocks",
            data.len()
        ));
    }
    let k = rc2_expand(key, eff_bits);
    let mut out = Vec::with_capacity(data.len());
    let mut prev = [0u8; 8];
    for chunk in data.chunks_exact(8) {
        let dec = rc2_decrypt_block(&k, chunk);
        for i in 0..8 {
            out.push(dec[i] ^ prev[i]);
        }
        prev.copy_from_slice(chunk);
    }
    Ok(out)
}
