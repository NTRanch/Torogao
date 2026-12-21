//! Maji_Iki 0.551 persisted-format recovery (programme:
//! full-re-animation-20261219; format-recovery leg, Owner ruling
//! 2026-12-20).
//!
//! Clean-room provenance: every format here was recovered from the
//! decompiled bodies of the 19 keeper-critical entries the 0.551
//! adaptation leg named NOT ADAPTED (adaptation ledger,
//! `docs/maji-0551-adaptation-ledger.md`), read firsthand in the
//! recovered 0.551 tree (`ReplayStartState.cs`, `InputRecorder.cs`,
//! `PlayLog.cs`, `RunTrace.cs`, plus `ReplayFiles.cs` for `BodyId`
//! and `Save.cs`/`Pla.cs` for the blob graph census). No real
//! artefact produced by the original (a `.detreplay` file, an
//! `input_rec.txt`, a `play_log_csv` value, a `run_trace.txt`)
//! exists in the estate holdings — the 0.551 distribution zip and
//! every seat were censused — so every verdict below is
//! code-evidenced, with constructed known-answer tests, and says so.
//!
//! Recovered and implemented here:
//! - the `#DETREPLAY` v2 run-file text and the v1 raw text
//!   (`input_rec.txt`), including the F-line run-length encoding,
//!   the input-mask bit packing, the D/M/C/G/R/K line rules, and
//!   `BodyId` (SHA-256 over the body lines);
//! - the `play_log_csv` row format and container rules;
//! - the `run_trace.txt` line format, the entity-set FNV checksum,
//!   and the value-assembly/diff rules of `RunTrace.Emit` that the
//!   file itself defines (scalar field formatting is delegated by
//!   the original to `AnchorStateDump.Format`, a different type;
//!   hosts supply those formatted values here);
//! - the start-state text envelope: GZip member + Base64
//!   (`ReplayStartState.ToText`/`FromText`).
//!
//! NOT recovered to byte grade, and therefore NOT implemented:
//! `ReplayStartState.Serialize`/`Deserialize` — the
//! BinaryFormatter (NRBF) graph of the private `Blob` type. The
//! envelope and the full member census are specified in the
//! adaptation ledger's format-recovery addendum; the byte-level
//! NRBF emission for `Pla`'s 249 members — above all the runtime
//! value types inside `Pla.extraData`
//! (`Dictionary<string, object>`) — is not determined by the code
//! alone, and no artefact exists to known-answer-test against.
//! Nothing here improvises it.

use std::collections::BTreeMap;
use std::fmt::Write as _;

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// A persisted-format decode failure. Every variant names the layer
/// that refused the input; decoders never guess past a defect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormatError {
    /// Base64 text carried a non-alphabet byte, bad padding, or a
    /// length that cannot encode whole bytes.
    BadBase64,
    /// The bytes are not a single GZip member (bad magic, unknown
    /// method, reserved flag bits, or a truncated header).
    BadGzipHeader,
    /// The DEFLATE stream is malformed or ends early.
    BadDeflate,
    /// The GZip trailer's CRC-32 does not match the decoded bytes.
    GzipCrcMismatch,
    /// The GZip trailer's ISIZE does not match the decoded length.
    GzipSizeMismatch,
    /// The decoded payload exceeds the recovery ceiling
    /// (`MAX_INFLATE_BYTES`); the original reads whole files into
    /// memory, this recovery does not follow it past the bound.
    InflatedTooLarge,
}

impl std::fmt::Display for FormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let msg = match self {
            FormatError::BadBase64 => "invalid base64 text",
            FormatError::BadGzipHeader => "invalid gzip header",
            FormatError::BadDeflate => "invalid deflate stream",
            FormatError::GzipCrcMismatch => "gzip CRC-32 mismatch",
            FormatError::GzipSizeMismatch => "gzip ISIZE mismatch",
            FormatError::InflatedTooLarge => "inflated payload over the recovery ceiling",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for FormatError {}

/// Largest payload the GZip decoder will materialise.
pub const MAX_INFLATE_BYTES: usize = 1 << 28;

// ---------------------------------------------------------------------------
// SHA-256 (FIPS 180-4) — needed by ReplayFiles.BodyId.
// ---------------------------------------------------------------------------

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// SHA-256 digest of `data`.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    let mut w = [0u32; 64];
    for block in msg.chunks_exact(64) {
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[4 * i],
                block[4 * i + 1],
                block[4 * i + 2],
                block[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// `ReplayFiles.BodyId`: the first 8 bytes of the SHA-256 of the
/// body lines (each line followed by `'\n'`, UTF-8), rendered as 16
/// lowercase hex characters. This is the `#id=` value of the v2
/// replay text.
pub fn replay_body_id(body_lines: &[String]) -> String {
    let mut text = String::new();
    for line in body_lines {
        text.push_str(line);
        text.push('\n');
    }
    let digest = sha256(text.as_bytes());
    let mut id = String::with_capacity(16);
    for byte in &digest[..8] {
        let _ = write!(id, "{byte:02x}");
    }
    id
}

/// `ReplayFiles.BodyLines`: the lines of a replay text that carry
/// the recording — non-empty and not starting with `'#'`.
pub fn replay_body_lines(text: &str) -> Vec<String> {
    text.split('\n')
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_string)
        .collect()
}

// ---------------------------------------------------------------------------
// CRC-32 (IEEE 802.3, reflected) — the GZip trailer checksum.
// ---------------------------------------------------------------------------

const fn build_crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

const CRC_TABLE: [u32; 256] = build_crc_table();

/// CRC-32 of `data` as used by the GZip trailer.
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &byte in data {
        c = CRC_TABLE[((c ^ u32::from(byte)) & 0xff) as usize] ^ (c >> 8);
    }
    c ^ 0xffff_ffff
}

// ---------------------------------------------------------------------------
// Base64 (RFC 4648, standard alphabet, padded, no line breaks) —
// the text layer of Convert.ToBase64String / FromBase64String.
// ---------------------------------------------------------------------------

const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encode exactly as `Convert.ToBase64String` does: standard
/// alphabet, `=` padding, no inserted line breaks.
pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(B64_ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            B64_ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64_ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

fn b64_value(byte: u8) -> Option<u32> {
    match byte {
        b'A'..=b'Z' => Some(u32::from(byte - b'A')),
        b'a'..=b'z' => Some(u32::from(byte - b'a') + 26),
        b'0'..=b'9' => Some(u32::from(byte - b'0') + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Decode as `Convert.FromBase64String` does: ASCII whitespace in
/// the text is ignored; anything else outside the alphabet, or a
/// misplaced/short padding, refuses the whole text.
pub fn base64_decode(text: &str) -> Result<Vec<u8>, FormatError> {
    let clean: Vec<u8> = text
        .bytes()
        .filter(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        .collect();
    if clean.is_empty() {
        return Ok(Vec::new());
    }
    if clean.len() % 4 != 0 {
        return Err(FormatError::BadBase64);
    }
    let mut out = Vec::with_capacity(clean.len() / 4 * 3);
    let groups = clean.len() / 4;
    for (gi, group) in clean.chunks_exact(4).enumerate() {
        let last = gi + 1 == groups;
        let pad = group.iter().filter(|&&b| b == b'=').count();
        if pad > 0 && (!last || pad > 2 || group[..4 - pad].contains(&b'=')) {
            return Err(FormatError::BadBase64);
        }
        let mut n: u32 = 0;
        for (i, &byte) in group.iter().enumerate() {
            let v = if byte == b'=' {
                0
            } else {
                b64_value(byte).ok_or(FormatError::BadBase64)?
            };
            n |= v << (18 - 6 * i);
        }
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// DEFLATE (RFC 1951) decode + stored-block encode, and the GZip
// member layer (RFC 1952).
// ---------------------------------------------------------------------------

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit_buf: u32,
    bit_len: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        BitReader {
            data,
            pos,
            bit_buf: 0,
            bit_len: 0,
        }
    }

    fn bits(&mut self, count: u32) -> Result<u32, FormatError> {
        while self.bit_len < count {
            let byte = *self.data.get(self.pos).ok_or(FormatError::BadDeflate)?;
            self.pos += 1;
            self.bit_buf |= u32::from(byte) << self.bit_len;
            self.bit_len += 8;
        }
        let value = self.bit_buf & ((1u32 << count) - 1);
        self.bit_buf >>= count;
        self.bit_len -= count;
        Ok(value)
    }

    fn align_byte(&mut self) {
        self.bit_buf = 0;
        self.bit_len = 0;
    }
}

/// A canonical Huffman decoder built from per-code-length counts.
struct Huffman {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Huffman {
        let mut counts = [0u16; 16];
        for &len in lengths {
            counts[len as usize] += 1;
        }
        counts[0] = 0;
        let mut offsets = [0u16; 16];
        for i in 1..16 {
            offsets[i] = offsets[i - 1] + counts[i - 1];
        }
        let mut symbols = vec![0u16; lengths.iter().filter(|&&l| l > 0).count()];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                symbols[offsets[len as usize] as usize] = sym as u16;
                offsets[len as usize] += 1;
            }
        }
        Huffman { counts, symbols }
    }

    fn decode(&self, reader: &mut BitReader) -> Result<u16, FormatError> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..16 {
            code |= reader.bits(1)? as i32;
            let count = i32::from(self.counts[len]);
            if code - count < first {
                let idx = index + (code - first);
                return self
                    .symbols
                    .get(idx as usize)
                    .copied()
                    .ok_or(FormatError::BadDeflate);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(FormatError::BadDeflate)
    }
}

const LENGTH_BASE: [usize; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [usize; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

fn inflate_block(
    reader: &mut BitReader,
    lit: &Huffman,
    dist: &Huffman,
    out: &mut Vec<u8>,
) -> Result<bool, FormatError> {
    loop {
        let sym = lit.decode(reader)?;
        match sym {
            0..=255 => {
                out.push(sym as u8);
                if out.len() > MAX_INFLATE_BYTES {
                    return Err(FormatError::InflatedTooLarge);
                }
            }
            256 => return Ok(true),
            257..=285 => {
                let i = (sym - 257) as usize;
                if i >= LENGTH_BASE.len() {
                    return Err(FormatError::BadDeflate);
                }
                let length = LENGTH_BASE[i] + reader.bits(LENGTH_EXTRA[i])? as usize;
                let dsym = dist.decode(reader)? as usize;
                if dsym >= DIST_BASE.len() {
                    return Err(FormatError::BadDeflate);
                }
                let distance = DIST_BASE[dsym] + reader.bits(DIST_EXTRA[dsym])? as usize;
                if distance > out.len() {
                    return Err(FormatError::BadDeflate);
                }
                let start = out.len() - distance;
                for k in 0..length {
                    let byte = out[start + k];
                    out.push(byte);
                }
                if out.len() > MAX_INFLATE_BYTES {
                    return Err(FormatError::InflatedTooLarge);
                }
            }
            _ => return Err(FormatError::BadDeflate),
        }
    }
}

/// Inflate a raw DEFLATE stream starting at `pos` in `data`.
/// Returns the decoded bytes and the offset just past the stream
/// (the byte holding the stream's final bits is consumed whole).
fn inflate(data: &[u8], pos: usize) -> Result<(Vec<u8>, usize), FormatError> {
    let mut reader = BitReader::new(data, pos);
    let mut out = Vec::new();
    loop {
        let bfinal = reader.bits(1)?;
        let btype = reader.bits(2)?;
        match btype {
            0 => {
                reader.align_byte();
                let len_bytes = reader
                    .data
                    .get(reader.pos..reader.pos + 4)
                    .ok_or(FormatError::BadDeflate)?;
                let len = usize::from(u16::from_le_bytes([len_bytes[0], len_bytes[1]]));
                let nlen = usize::from(u16::from_le_bytes([len_bytes[2], len_bytes[3]]));
                if len != (!nlen & 0xffff) {
                    return Err(FormatError::BadDeflate);
                }
                reader.pos += 4;
                let stored = reader
                    .data
                    .get(reader.pos..reader.pos + len)
                    .ok_or(FormatError::BadDeflate)?;
                out.extend_from_slice(stored);
                reader.pos += len;
                if out.len() > MAX_INFLATE_BYTES {
                    return Err(FormatError::InflatedTooLarge);
                }
            }
            1 => {
                let mut lit_lengths = [0u8; 288];
                for (i, len) in lit_lengths.iter_mut().enumerate() {
                    *len = match i {
                        0..=143 => 8,
                        144..=255 => 9,
                        256..=279 => 7,
                        _ => 8,
                    };
                }
                let lit = Huffman::new(&lit_lengths);
                let dist = Huffman::new(&[5u8; 30]);
                inflate_block(&mut reader, &lit, &dist, &mut out)?;
            }
            2 => {
                let hlit = reader.bits(5)? as usize + 257;
                let hdist = reader.bits(5)? as usize + 1;
                let hclen = reader.bits(4)? as usize + 4;
                const ORDER: [usize; 19] = [
                    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                ];
                let mut code_lengths = [0u8; 19];
                for i in 0..hclen {
                    code_lengths[ORDER[i]] = reader.bits(3)? as u8;
                }
                let code_huff = Huffman::new(&code_lengths);
                let total = hlit + hdist;
                let mut lengths = vec![0u8; total];
                let mut i = 0;
                while i < total {
                    let sym = code_huff.decode(&mut reader)?;
                    match sym {
                        0..=15 => {
                            lengths[i] = sym as u8;
                            i += 1;
                        }
                        16 => {
                            if i == 0 {
                                return Err(FormatError::BadDeflate);
                            }
                            let prev = lengths[i - 1];
                            let repeat = 3 + reader.bits(2)? as usize;
                            for _ in 0..repeat {
                                if i >= total {
                                    return Err(FormatError::BadDeflate);
                                }
                                lengths[i] = prev;
                                i += 1;
                            }
                        }
                        17 => {
                            let repeat = 3 + reader.bits(3)? as usize;
                            i += repeat;
                            if i > total {
                                return Err(FormatError::BadDeflate);
                            }
                        }
                        18 => {
                            let repeat = 11 + reader.bits(7)? as usize;
                            i += repeat;
                            if i > total {
                                return Err(FormatError::BadDeflate);
                            }
                        }
                        _ => return Err(FormatError::BadDeflate),
                    }
                }
                if lengths.len() < hlit + hdist {
                    return Err(FormatError::BadDeflate);
                }
                let lit = Huffman::new(&lengths[..hlit]);
                let dist = Huffman::new(&lengths[hlit..]);
                inflate_block(&mut reader, &lit, &dist, &mut out)?;
            }
            _ => return Err(FormatError::BadDeflate),
        }
        if bfinal == 1 {
            break;
        }
    }
    Ok((out, reader.pos))
}

/// Encode `data` as one GZip member: fixed header (no name, no
/// extra field, MTIME 0), DEFLATE stored blocks, CRC-32 + ISIZE
/// trailer. Deterministic — the same input always yields the same
/// member. (The original's `GZipStream` writes a compressed
/// DEFLATE stream; the member grammar is the format, and
/// `gzip_decode` here — like `FromText` — accepts any conforming
/// member. Encoder byte-identity with the original's compressor
/// is not part of the format and is not claimed.)
pub fn gzip_encode(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 24);
    out.extend_from_slice(&[0x1f, 0x8b, 0x08, 0x00, 0, 0, 0, 0, 0x00, 0x00]);
    if data.is_empty() {
        out.extend_from_slice(&[0x01, 0x00, 0x00, 0xff, 0xff]);
    } else {
        let mut chunks = data.chunks(65535).peekable();
        while let Some(chunk) = chunks.next() {
            let bfinal = if chunks.peek().is_none() { 1u8 } else { 0u8 };
            out.push(bfinal);
            let len = chunk.len() as u16;
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&(!len).to_le_bytes());
            out.extend_from_slice(chunk);
        }
    }
    out.extend_from_slice(&crc32(data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

/// Decode one GZip member, verifying the trailer. Refuses
/// multi-member input the way a single `GZipStream` read would
/// surface it: the first member is decoded and trailing bytes
/// after its trailer are ignored by the stream — here they are
/// refused instead, so a truncated or doubled member never passes
/// silently.
pub fn gzip_decode(data: &[u8]) -> Result<Vec<u8>, FormatError> {
    if data.len() < 18 || data[0] != 0x1f || data[1] != 0x8b || data[2] != 0x08 {
        return Err(FormatError::BadGzipHeader);
    }
    let flg = data[3];
    if flg & 0xe0 != 0 {
        return Err(FormatError::BadGzipHeader);
    }
    let mut pos = 10;
    if flg & 0x04 != 0 {
        // FEXTRA
        let xlen = data
            .get(pos..pos + 2)
            .map(|b| usize::from(u16::from_le_bytes([b[0], b[1]])))
            .ok_or(FormatError::BadGzipHeader)?;
        pos += 2 + xlen;
    }
    if flg & 0x08 != 0 {
        // FNAME, zero-terminated
        while data.get(pos).copied().unwrap_or(0) != 0 {
            pos += 1;
        }
        pos += 1;
    }
    if flg & 0x10 != 0 {
        // FCOMMENT, zero-terminated
        while data.get(pos).copied().unwrap_or(0) != 0 {
            pos += 1;
        }
        pos += 1;
    }
    if flg & 0x02 != 0 {
        // FHCRC
        pos += 2;
    }
    if pos >= data.len() {
        return Err(FormatError::BadGzipHeader);
    }
    let (out, end) = inflate(data, pos)?;
    let trailer = data.get(end..end + 8).ok_or(FormatError::BadGzipHeader)?;
    let crc = u32::from_le_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
    let isize = u32::from_le_bytes([trailer[4], trailer[5], trailer[6], trailer[7]]);
    if crc32(&out) != crc {
        return Err(FormatError::GzipCrcMismatch);
    }
    if out.len() as u32 != isize {
        return Err(FormatError::GzipSizeMismatch);
    }
    if end + 8 != data.len() {
        return Err(FormatError::BadGzipHeader);
    }
    Ok(out)
}

/// `ReplayStartState.ToText`: GZip-compress the raw blob bytes and
/// render the member as Base64.
pub fn start_state_to_text(raw: &[u8]) -> String {
    base64_encode(&gzip_encode(raw))
}

/// `ReplayStartState.FromText`: Base64-decode and gunzip back to
/// the raw blob bytes. Any defect refuses the whole text (the
/// original surfaces it as a caught exception and a null apply).
pub fn start_state_from_text(text: &str) -> Result<Vec<u8>, FormatError> {
    gzip_decode(&base64_decode(text)?)
}

// ---------------------------------------------------------------------------
// .NET float "R" rendering — the F-line coordinate format.
// ---------------------------------------------------------------------------

/// Render an `f32` the way .NET's `Single.ToString("R",
/// InvariantCulture)` does: the shortest digit string that
/// round-trips (the runtime tries 7 significant digits, then 9),
/// in fixed notation unless the decimal exponent falls outside
/// the general-format window for that precision, in which case
/// scientific notation with an `E`, an explicit sign, and at
/// least two exponent digits. The digit generation itself is
/// delegated to Rust's shortest-round-trip rendering; the
/// notation choice and exponent dressing follow the .NET rules.
pub fn format_f32_r(value: f32) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    if value == 0.0 {
        return if value.is_sign_negative() {
            "-0".to_string()
        } else {
            "0".to_string()
        };
    }
    // Shortest round-trip digits + decimal exponent, from Rust's
    // scientific rendering: "-d.ddddde±X" (single-digit mantissa
    // has no point).
    let sci = format!("{:e}", value.abs());
    let (mantissa, exp_text) = sci.split_once('e').expect("scientific form has e");
    let exp: i32 = exp_text.parse().expect("exponent parses");
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    // Position of the decimal point relative to the digit string:
    // value = 0.digits * 10^(point) in .NET's accounting; the
    // first digit sits at 10^(point-1).
    let point = exp + 1;
    let precision: i32 = if digits.len() <= 7 { 7 } else { 9 };
    let sign = if value < 0.0 { "-" } else { "" };
    if point > precision || point <= -4 {
        // Scientific: d[.ddd]E±XX
        let mut out = String::from(sign);
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        let e = point - 1;
        let _ = write!(out, "E{}{:02}", if e < 0 { "-" } else { "+" }, e.abs());
        out
    } else if point <= 0 {
        // 0.000ddd
        let mut out = String::from(sign);
        out.push_str("0.");
        for _ in 0..(-point) {
            out.push('0');
        }
        out.push_str(&digits);
        out
    } else if (point as usize) >= digits.len() {
        // ddd000
        let mut out = String::from(sign);
        out.push_str(&digits);
        for _ in 0..(point as usize - digits.len()) {
            out.push('0');
        }
        out
    } else {
        // ddd.ddd
        let mut out = String::from(sign);
        out.push_str(&digits[..point as usize]);
        out.push('.');
        out.push_str(&digits[point as usize..]);
        out
    }
}

// ---------------------------------------------------------------------------
// InputRecorder — the #DETREPLAY formats.
// ---------------------------------------------------------------------------

/// `InputRecorder.HeaderSafe`: the value with every control
/// character removed (header fields are single-line by
/// construction; this is what keeps them that way).
pub fn header_safe(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

/// The recorded input mask `InputRecorder.Capture` packs from the
/// frame's button states: bit 0 done, 1 cancel, 2 sub1, 3 sub2,
/// 4 sp1, 5 l, 6 walker.
pub fn capture_mask(
    done: bool,
    cancel: bool,
    sub1: bool,
    sub2: bool,
    sp1: bool,
    l: bool,
    walker: bool,
) -> i32 {
    (done as i32)
        | (cancel as i32) << 1
        | (sub1 as i32) << 2
        | (sub2 as i32) << 3
        | (sp1 as i32) << 4
        | (l as i32) << 5
        | (walker as i32) << 6
}

/// `InputRecorder.FormatRun`: one F line —
/// `F {x:R} {y:R} {mask} {count}`.
pub fn format_run(x: f32, y: f32, mask: i32, count: i32) -> String {
    format!(
        "F {} {} {} {}",
        format_f32_r(x),
        format_f32_r(y),
        mask,
        count
    )
}

/// One frame's worth of side-band records as `CommitFrame` sees
/// them: the ops recorded *for this frame* (the original tags each
/// pending list with the frame it was recorded on and drops the
/// list if the frame has moved on — the host performs that
/// tagging; what reaches this type is already this frame's).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameSideBand {
    /// A pending directive (`RecordDirective`), emitted as a
    /// `D ` line ahead of the frame's F run.
    pub directive: Option<String>,
    /// Mouse ops (`RecordMouseOp`), emitted as `M {op} {arg}`.
    pub mouse_ops: Vec<String>,
    /// Picks (`RecordPick`), emitted as `C {pick}`.
    pub picks: Vec<String>,
    /// Guide ops (`RecordGuideOp`), emitted as `G {op}`.
    pub guide_ops: Vec<String>,
    /// The TA snapshot payload for a `K ` line, when the host's
    /// cadence check (every 600 TA frames, guide popup closed)
    /// fires on this frame.
    pub ta_snapshot: Option<String>,
}

/// What one `commit_frame` did, mirroring the original's branches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitOutcome {
    /// The frame advanced the recording.
    Advanced,
    /// The frame did not advance; the recorder entered pause
    /// (flushing the open F run) on this call.
    PausedEntered,
    /// The frame did not advance; the recorder was already paused.
    PausedContinued,
}

/// The format core of `InputRecorder`: the run-length-encoded
/// F-run state, the emitted line stream, and the pause machine.
/// Game-state coupling (menu targets, score bookkeeping, the
/// 300-frame file flush) stays with the host — this type owns
/// exactly the bytes: which lines exist, in which order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReplayRecorder {
    runs: Vec<String>,
    cur: Option<(f32, f32, i32, i32)>,
    paused: bool,
    paused_frames: u32,
    frames_total: u32,
    ta_frames: u32,
}

impl ReplayRecorder {
    /// A recorder in the state `OnRunAnchor`/`OnBattleAnchor`
    /// leave behind: armed, paused, nothing recorded.
    pub fn new_armed() -> ReplayRecorder {
        ReplayRecorder {
            paused: true,
            ..ReplayRecorder::default()
        }
    }

    /// The emitted body lines, in order.
    pub fn runs(&self) -> &[String] {
        &self.runs
    }

    /// Frames advanced (`#frames=`).
    pub fn frames_total(&self) -> u32 {
        self.frames_total
    }

    /// TA frames advanced (`#ta_frames=`).
    pub fn ta_frames(&self) -> u32 {
        self.ta_frames
    }

    /// Paused frames skipped since the last resume.
    pub fn paused_frames(&self) -> u32 {
        self.paused_frames
    }

    /// Whether the recorder is in the paused state.
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// The currently open F run, if any, as its formatted line —
    /// the v1 raw writer appends exactly this after the body.
    pub fn open_run_line(&self) -> Option<String> {
        self.cur
            .filter(|&(_, _, _, count)| count > 0)
            .map(|(x, y, mask, count)| format_run(x, y, mask, count))
    }

    /// `PushCurrentRun`: flush the open F run into the stream.
    pub fn push_current_run(&mut self) {
        if let Some((x, y, mask, count)) = self.cur.take() {
            if count > 0 {
                self.runs.push(format_run(x, y, mask, count));
            }
        }
    }

    /// `RecordRoll`: close the open run and emit an `R ` line.
    pub fn record_roll(&mut self, roll: &str) {
        self.push_current_run();
        self.runs.push(format!("R {roll}"));
    }

    /// `CommitFrame` for one logic frame. `captured` is the
    /// frame's captured input (position + mask) when a capture was
    /// registered for exactly this frame, else `None`;
    /// `sim_advanced` is the host's simulation-advance flag (in
    /// run mode the original forces it true); `in_ta` marks a TA
    /// (stage-entry) frame for the `ta_frames` counter and the
    /// 600-frame snapshot cadence.
    pub fn commit_frame(
        &mut self,
        sim_advanced: bool,
        captured: Option<(f32, f32, i32)>,
        side: FrameSideBand,
        in_ta: bool,
    ) -> CommitOutcome {
        if !sim_advanced || captured.is_none() {
            // The directive and side-band are dropped, not queued.
            if !self.paused {
                self.paused = true;
                self.paused_frames = 0;
                self.push_current_run();
                self.paused_frames += 1;
                return CommitOutcome::PausedEntered;
            }
            self.paused_frames += 1;
            return CommitOutcome::PausedContinued;
        }
        let (x, y, mask) = captured.expect("checked above");
        if self.paused {
            self.paused = false;
        }
        if let Some(directive) = &side.directive {
            self.push_current_run();
            self.runs.push(format!("D {directive}"));
        } else if let Some((cx, cy, cmask, count)) = self.cur {
            if cmask == mask && cx == x && cy == y {
                self.cur = Some((cx, cy, cmask, count + 1));
            } else {
                self.push_current_run();
                self.cur = Some((x, y, mask, 1));
            }
        } else {
            self.cur = Some((x, y, mask, 1));
        }
        if !(side.mouse_ops.is_empty() && side.picks.is_empty() && side.guide_ops.is_empty()) {
            self.push_current_run();
            for op in &side.mouse_ops {
                self.runs.push(format!("M {op}"));
            }
            for pick in &side.picks {
                self.runs.push(format!("C {pick}"));
            }
            for op in &side.guide_ops {
                self.runs.push(format!("G {op}"));
            }
        }
        self.frames_total += 1;
        if in_ta {
            self.ta_frames += 1;
            if self.ta_frames % 600 == 0 {
                if let Some(snapshot) = &side.ta_snapshot {
                    self.push_current_run();
                    self.runs.push(format!("K {snapshot}"));
                }
            }
        }
        CommitOutcome::Advanced
    }
}

/// The header fields of the v2 run file, in `BuildReplayText`
/// order. Values the original reads from game state arrive here
/// as plain data; `build` is the game version string and
/// `recorded_at` the pre-formatted `yyyy-MM-dd HH:mm` stamp.
#[derive(Clone, Debug, PartialEq)]
pub struct ReplayTextHeader {
    pub build: String,
    pub end_defeat_watch: bool,
    pub recorded_at: String,
    pub stage: i32,
    pub seed: u32,
    pub reset_seed: u32,
    pub frames: u32,
    pub ta_frames: u32,
    pub floor: i32,
    pub cleared: bool,
    pub fuck_count: i32,
    pub score: i32,
    pub score_exp: i32,
    pub acme_max: i32,
    pub acme_max_exp: i32,
    /// `ReplayShare.ClearRankAtRunEnd(stage)`, host-computed.
    pub clear_rank: String,
    pub inmon_lv: i32,
    pub hands: String,
    pub zetcho: String,
    pub zetcho_owned: String,
    pub premium: i32,
    pub loop_count: i32,
    pub tier: i32,
    pub jailbreak: String,
    pub jailbreak_ok: bool,
    pub autoplay: bool,
    /// The nickname, already passed through the original's
    /// nickname sanitiser by the host.
    pub nick: String,
    /// `(rule, caps)` when a rank run was noted.
    pub rank: Option<(String, String)>,
    /// `Some("product")` / `Some("dev")` on dev builds only.
    pub dev_data: Option<String>,
    /// The dev-knobs string; emitted only when non-empty (and,
    /// in the original, only on dev builds — the host passes an
    /// empty string otherwise).
    pub dev_knobs: String,
    /// The `#start_state=` payload (`ReplayStartState.Capture()`
    /// text), when one was captured.
    pub start_state: Option<String>,
}

/// `InputRecorder.BuildReplayText`: the complete v2 run file.
/// Every line ends with `'\n'`, including the last body line;
/// the file is written as UTF-8 without a BOM
/// (`File.WriteAllText` via `ReplayFiles.Write`).
pub fn build_replay_text(header: &ReplayTextHeader, runs: &[String]) -> String {
    let mut s = String::new();
    s.push_str("#DETREPLAY v2-run\n");
    s.push_str("#format=2\n");
    let _ = writeln!(s, "#build={}", header.build);
    s.push_str("#replay_ver=34\n");
    s.push_str("#bgm_floor_reset=0\n");
    if header.end_defeat_watch {
        s.push_str("#end=defeat_watch\n");
    }
    let _ = writeln!(s, "#recorded_at={}", header.recorded_at);
    let _ = writeln!(s, "#stage={}", header.stage);
    let _ = writeln!(s, "#seed={}", header.seed);
    let _ = writeln!(s, "#reset_seed={}", header.reset_seed);
    let _ = writeln!(s, "#frames={}", header.frames);
    let _ = writeln!(s, "#ta_frames={}", header.ta_frames);
    let _ = writeln!(s, "#floor={}", header.floor);
    let _ = writeln!(s, "#cleared={}", header.cleared as i32);
    let _ = writeln!(s, "#fuck={}", header.fuck_count);
    let _ = writeln!(s, "#score={}", header.score);
    let _ = writeln!(s, "#score_exp={}", header.score_exp);
    let _ = writeln!(s, "#acme_max={}", header.acme_max);
    let _ = writeln!(s, "#acme_max_exp={}", header.acme_max_exp);
    let _ = writeln!(s, "#clear_rank={}", header.clear_rank);
    let _ = writeln!(s, "#inmon_lv={}", header.inmon_lv);
    let _ = writeln!(s, "#hands={}", header.hands);
    let _ = writeln!(s, "#zetcho={}", header.zetcho);
    let _ = writeln!(s, "#zetcho_owned={}", header.zetcho_owned);
    let _ = writeln!(s, "#premium={}", header.premium);
    let _ = writeln!(s, "#loop={}", header.loop_count);
    let _ = writeln!(s, "#tier={}", header.tier);
    let _ = writeln!(s, "#jailbreak={}", header_safe(&header.jailbreak));
    let _ = writeln!(s, "#jailbreak_ok={}", header.jailbreak_ok as i32);
    let _ = writeln!(s, "#autoplay={}", header.autoplay as i32);
    let _ = writeln!(s, "#nick={}", header.nick);
    if let Some((rule, caps)) = &header.rank {
        let _ = writeln!(s, "#rank={}", header_safe(rule));
        let _ = writeln!(s, "#rank_caps={}", header_safe(caps));
    }
    if let Some(data) = &header.dev_data {
        let _ = writeln!(s, "#data={data}");
    }
    if !header.dev_knobs.is_empty() {
        let _ = writeln!(s, "#dev_knobs={}", header.dev_knobs);
    }
    let _ = writeln!(s, "#id={}", replay_body_id(runs));
    if let Some(start_state) = &header.start_state {
        let _ = writeln!(s, "#start_state={start_state}");
    }
    for run in runs {
        s.push_str(run);
        s.push('\n');
    }
    s
}

/// The header fields of the v1 raw file (`input_rec.txt`), in
/// `WriteFile` order.
#[derive(Clone, Debug, PartialEq)]
pub struct RawTextHeader {
    pub build: String,
    pub run_mode: bool,
    pub stage: i32,
    pub seed: u32,
    pub reset_seed: u32,
    pub loop_count: i32,
    pub tier: i32,
    pub dev_data: Option<String>,
    pub dev_knobs: String,
    pub start_state: Option<String>,
    pub frames: u32,
}

/// The v1 raw file's first line — a format magic constant,
/// carried verbatim because the byte format names it.
pub const RAW_V1_FIRST_LINE: &str =
    "#DETREPLAY v1 raw (frame0 = BattleReStart の次の sim駆動フレーム)";

/// The v1 raw file's run-mode line — likewise a format constant.
pub const RAW_V1_MODE_LINE: &str =
    "#mode=run (frame0 = 入場アンカーの次の論理フレーム・D 行=状態を書き換える directive)";

/// `InputRecorder.WriteFile`: the complete v1 raw text. After the
/// body lines, the still-open F run is appended (the writer peeks
/// the current run instead of flushing it). Written as UTF-8
/// without a BOM.
pub fn build_raw_text(header: &RawTextHeader, runs: &[String], open_run: Option<&str>) -> String {
    let mut s = String::new();
    s.push_str(RAW_V1_FIRST_LINE);
    s.push('\n');
    let _ = writeln!(s, "#build={}", header.build);
    s.push_str("#replay_ver=34\n");
    if header.run_mode {
        s.push_str(RAW_V1_MODE_LINE);
        s.push('\n');
        let _ = writeln!(s, "#stage={}", header.stage);
        let _ = writeln!(s, "#seed={}", header.seed);
        let _ = writeln!(s, "#reset_seed={}", header.reset_seed);
        let _ = writeln!(s, "#loop={}", header.loop_count);
        let _ = writeln!(s, "#tier={}", header.tier);
        if let Some(data) = &header.dev_data {
            let _ = writeln!(s, "#data={data}");
        }
        if !header.dev_knobs.is_empty() {
            let _ = writeln!(s, "#dev_knobs={}", header.dev_knobs);
        }
        if let Some(start_state) = &header.start_state {
            let _ = writeln!(s, "#start_state={start_state}");
        }
    }
    let _ = writeln!(s, "#frames={}", header.frames);
    for run in runs {
        s.push_str(run);
        s.push('\n');
    }
    if let Some(open) = open_run {
        s.push_str(open);
        s.push('\n');
    }
    s
}

// ---------------------------------------------------------------------------
// PlayLog — the play_log_csv row format.
// ---------------------------------------------------------------------------

/// Libraries tracked per row (`PlayLog.LIB_COUNT`).
pub const PLAY_LOG_LIBS: usize = 6;
/// Input channels tracked per row (`PlayLog.INPUT_COUNT`).
pub const PLAY_LOG_INPUTS: usize = 4;
/// Rows the container keeps (`PlayLog.KEEP_VERSIONS`).
pub const PLAY_LOG_KEEP_VERSIONS: usize = 4;

/// One `PlayLog.Row`: counters for one game version. `ver` is the
/// version string, `last` the `yyyyMMdd` last-played stamp.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayRow {
    pub ver: String,
    pub boot: i32,
    pub enter: [i32; PLAY_LOG_LIBS],
    pub clear: [i32; PLAY_LOG_LIBS],
    pub death: [i32; PLAY_LOG_LIBS],
    pub max_floor: [i32; PLAY_LOG_LIBS],
    pub input: [i32; PLAY_LOG_INPUTS],
    pub last: String,
}

/// `int.TryParse` as the original applies it: a failed parse
/// assigns 0 (it does not leave the previous value standing).
fn try_parse_i32(text: &str) -> i32 {
    // .NET's TryParse accepts leading/trailing whitespace and a
    // leading sign; Rust's parser accepts the sign but not the
    // whitespace, so trim first.
    text.trim().parse::<i32>().unwrap_or(0)
}

/// `Mathf.RoundToInt`: round half to even, saturating to the
/// `i32` range.
pub fn round_half_even_i32(value: f32) -> i32 {
    if value.is_nan() {
        return 0;
    }
    let rounded = value.round_ties_even();
    if rounded >= i32::MAX as f32 {
        return i32::MAX;
    }
    if rounded <= i32::MIN as f32 {
        return i32::MIN;
    }
    rounded as i32
}

/// `PlayLog.Rows`: split the persisted container into rows —
/// split on `'\n'`, drop empty entries, keep everything else
/// byte-for-byte (a stray `'\r'` survives, exactly as in the
/// original).
pub fn play_log_rows(container: &str) -> Vec<String> {
    container
        .split('\n')
        .filter(|row| !row.is_empty())
        .map(str::to_string)
        .collect()
}

/// `PlayLog.Parse`: read one row's `key=value` fields (split on
/// `';'`, first `'='` separates, a token with no `'='` or an
/// empty key is skipped) into `into`. Deliberately lenient, as
/// the original is: unknown keys are ignored — including `t`,
/// which is written but never read back — and each known counter
/// is assigned through `try_parse_i32`, so a malformed value
/// zeroes its field. `kN` keys address the per-library counters
/// in `enter/clear/death/maxFloor` slash order.
pub fn parse_play_row(row: &str, into: &mut PlayRow) {
    for token in row.split(';') {
        let Some(eq) = token.find('=') else {
            continue;
        };
        if eq == 0 {
            continue;
        }
        let key = &token[..eq];
        let value = &token[eq + 1..];
        match key {
            "v" => into.ver = value.to_string(),
            "boot" => into.boot = try_parse_i32(value),
            "last" => into.last = value.to_string(),
            "in" => {
                for (i, part) in value.split('/').take(PLAY_LOG_INPUTS).enumerate() {
                    into.input[i] = try_parse_i32(part);
                }
            }
            _ => {
                let bytes = key.as_bytes();
                if bytes.len() >= 2 && bytes[0] == b'k' {
                    if let Ok(lib) = key[1..].trim().parse::<i32>() {
                        if (0..PLAY_LOG_LIBS as i32).contains(&lib) {
                            let lib = lib as usize;
                            let parts: Vec<&str> = value.split('/').collect();
                            if !parts.is_empty() {
                                into.enter[lib] = try_parse_i32(parts[0]);
                            }
                            if parts.len() > 1 {
                                into.clear[lib] = try_parse_i32(parts[1]);
                            }
                            if parts.len() > 2 {
                                into.death[lib] = try_parse_i32(parts[2]);
                            }
                            if parts.len() > 3 {
                                into.max_floor[lib] = try_parse_i32(parts[3]);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// `PlayLog.Serialize`: one row, exactly —
/// `v={ver};t={playSeconds};boot={boot}`, then `;k{i}=e/c/d/f`
/// for each library with any non-zero counter, then
/// `;in={a}/{b}/{c}/{d}` when any input counter is non-zero,
/// then `;last={last}` when non-empty. `play_seconds` is the
/// version's accumulated play time, rounded by the caller-facing
/// rule (`Mathf.RoundToInt`) inside this function from the raw
/// seconds value.
pub fn serialize_play_row(row: &PlayRow, play_seconds: f32) -> String {
    let mut s = String::new();
    let _ = write!(s, "v={}", row.ver);
    let _ = write!(s, ";t={}", round_half_even_i32(play_seconds));
    let _ = write!(s, ";boot={}", row.boot);
    for i in 0..PLAY_LOG_LIBS {
        if row.enter[i] != 0 || row.clear[i] != 0 || row.death[i] != 0 || row.max_floor[i] != 0 {
            let _ = write!(
                s,
                ";k{}={}/{}/{}/{}",
                i, row.enter[i], row.clear[i], row.death[i], row.max_floor[i]
            );
        }
    }
    if row.input.iter().sum::<i32>() > 0 {
        let _ = write!(
            s,
            ";in={}/{}/{}/{}",
            row.input[0], row.input[1], row.input[2], row.input[3]
        );
    }
    if !row.last.is_empty() {
        let _ = write!(s, ";last={}", row.last);
    }
    s
}

/// `PlayLog.Load`'s row selection: a fresh row for `version`,
/// with the first stored row that belongs to it parsed in. A row
/// belongs to the version when it starts with `v={version};` or
/// is exactly `v={version}` (the original's condition).
pub fn load_play_row(container: &str, version: &str) -> PlayRow {
    let mut row = PlayRow {
        ver: version.to_string(),
        ..PlayRow::default()
    };
    let prefix = format!("v={version};");
    let exact = format!("v={version}");
    for stored in play_log_rows(container) {
        if stored.starts_with(&prefix) || stored == exact {
            parse_play_row(&stored, &mut row);
            break;
        }
    }
    row
}

/// `PlayLog.Flush`: commit `row` into the container — replace
/// the stored row for its version (same belonging rule as
/// `load_play_row`), or append it; then drop rows from the front
/// while more than `PLAY_LOG_KEEP_VERSIONS` remain; join with
/// `'\n'` (no trailing newline).
pub fn flush_play_log(container: &str, row: &PlayRow, play_seconds: f32) -> String {
    let mut rows = play_log_rows(container);
    let text = serialize_play_row(row, play_seconds);
    let prefix = format!("v={};", row.ver);
    let exact = format!("v={}", row.ver);
    let mut replaced = false;
    for stored in rows.iter_mut() {
        if stored.starts_with(&prefix) || *stored == exact {
            *stored = text.clone();
            replaced = true;
            break;
        }
    }
    if !replaced {
        rows.push(text);
    }
    while rows.len() > PLAY_LOG_KEEP_VERSIONS {
        rows.remove(0);
    }
    rows.join("\n")
}

// ---------------------------------------------------------------------------
// RunTrace — the run_trace.txt line format and Emit's value rules.
// ---------------------------------------------------------------------------

/// `RunTrace.WriteLine`: `{rel}\t{key}\t{value}` + `'\n'`, with
/// every tab inside the value replaced by a space (keys are
/// constructed tab-free by the emitters). The file itself is a
/// `StreamWriter` over UTF-8 without a BOM.
pub fn trace_line(rel: i32, key: &str, value: &str) -> String {
    let mut s = String::new();
    let _ = write!(s, "{rel}\t{key}\t");
    s.push_str(&value.replace('\t', " "));
    s.push('\n');
    s
}

/// The entity-set checksum at the heart of `RunTrace.Emit`: a
/// doubled FNV-1a pass over the set's `i32` data — per element,
/// xor the full value, multiply by the FNV prime, xor the value's
/// arithmetic `>> 16`, multiply again — rendered
/// `{len}#{hash:x8}`. This is the exact-match desync fingerprint
/// the trace compares frame over frame.
pub fn entity_set_data_value(data: &[i32]) -> String {
    let mut hash: u32 = 2166136261;
    for &value in data {
        hash ^= value as u32;
        hash = hash.wrapping_mul(16777619);
        hash ^= (value >> 16) as u32;
        hash = hash.wrapping_mul(16777619);
    }
    format!("{}#{:08x}", data.len(), hash)
}

/// The entity-set active-index value: the active count, then
/// `,{idx}` for each slot below both the active count and the
/// index array's length.
pub fn entity_set_active_value(active_count: i32, active_idx: &[i32]) -> String {
    let mut s = active_count.to_string();
    for k in 0..active_count.max(0) {
        if (k as usize) < active_idx.len() {
            let _ = write!(s, ",{}", active_idx[k as usize]);
        } else {
            break;
        }
    }
    s
}

/// One pooled object's segment inside a pool line, as `Emit`
/// assembles it: `{index}`, then `:{x},{y}` when the type has
/// position getters, then `>{uid}` when it has a target-uid
/// getter, then `|{extra}` per extra field, then `;`. The values
/// arrive pre-rendered (the original uses invariant-culture
/// `Convert.ToString` on the reflected values).
pub fn pool_object_segment(
    index: usize,
    pos: Option<(&str, &str)>,
    target_uid: Option<&str>,
    extras: &[String],
) -> String {
    let mut s = index.to_string();
    if let Some((x, y)) = pos {
        let _ = write!(s, ":{x},{y}");
    }
    if let Some(uid) = target_uid {
        let _ = write!(s, ">{uid}");
    }
    for extra in extras {
        let _ = write!(s, "|{extra}");
    }
    s.push(';');
    s
}

/// The change-detection state of `RunTrace.Emit`, at the level
/// the file format defines: per-set data/active values, per-pool
/// assembled strings, and per-note values. A line is produced
/// exactly when the freshly assembled value differs from the one
/// last emitted under the same key. (The per-field target walk
/// delegates scalar rendering to `AnchorStateDump.Format`; hosts
/// feed those rendered values through `emit_field`.)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TraceDiffer {
    fields: BTreeMap<String, String>,
    sets: BTreeMap<String, (String, String)>,
    pools: BTreeMap<String, String>,
    notes: BTreeMap<String, String>,
}

impl TraceDiffer {
    /// A differ with nothing emitted yet — the state `Arm`
    /// starts from.
    pub fn new() -> TraceDiffer {
        TraceDiffer::default()
    }

    /// One target field's rendered value under `Target.field`:
    /// emits its line when the value changed since the last
    /// emission (the first sighting always emits).
    pub fn emit_field(&mut self, rel: i32, key: &str, value: &str) -> Option<String> {
        if self.fields.get(key).map(String::as_str) == Some(value) {
            return None;
        }
        self.fields.insert(key.to_string(), value.to_string());
        Some(trace_line(rel, key, value))
    }

    /// One entity set: emits the `{name}.data` line when the
    /// checksum value changed, then the `{name}.activeIdx` line
    /// when that value changed — in that order, as `Emit` does.
    pub fn emit_set(
        &mut self,
        rel: i32,
        name: &str,
        data: &[i32],
        active_count: i32,
        active_idx: &[i32],
    ) -> Vec<String> {
        let data_value = entity_set_data_value(data);
        let active_value = entity_set_active_value(active_count, active_idx);
        let prev = self.sets.get(name).cloned();
        let mut lines = Vec::new();
        if prev.as_ref().map(|p| &p.0) != Some(&data_value) {
            lines.push(trace_line(rel, &format!("{name}.data"), &data_value));
        }
        if prev.as_ref().map(|p| &p.1) != Some(&active_value) {
            lines.push(trace_line(rel, &format!("{name}.activeIdx"), &active_value));
        }
        self.sets
            .insert(name.to_string(), (data_value, active_value));
        lines
    }

    /// One pool type's assembled string under `Pool.{name}`:
    /// emits when changed; an empty assembly is written as `-`.
    pub fn emit_pool(&mut self, rel: i32, name: &str, assembled: &str) -> Option<String> {
        if self.pools.get(name).map(String::as_str) == Some(assembled) {
            return None;
        }
        self.pools.insert(name.to_string(), assembled.to_string());
        let shown = if assembled.is_empty() { "-" } else { assembled };
        Some(trace_line(rel, &format!("Pool.{name}"), shown))
    }

    /// The frame's notes, in first-noted order: emits each note
    /// whose value changed since its last emission. `Emit`
    /// clears the pending note set every frame; the differ keeps
    /// only the last-emitted values, which is the part the file
    /// format depends on.
    pub fn emit_notes(&mut self, rel: i32, notes: &[(String, String)]) -> Vec<String> {
        let mut lines = Vec::new();
        for (key, value) in notes {
            if self.notes.get(key).map(String::as_str) != Some(value.as_str()) {
                self.notes.insert(key.clone(), value.clone());
                lines.push(trace_line(rel, key, value));
            }
        }
        lines
    }
}
