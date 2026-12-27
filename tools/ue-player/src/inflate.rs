//! DEFLATE (RFC 1951) with zlib (RFC 1950) and gzip (RFC 1952)
//! wrappers, hand-rolled: the tools/ form is zero-dependency.
//! Output is bounded by the caller's declared size; a stream
//! that produces more is refused, never buffered unboundedly.

use crate::err::{Result, UeError};

const MAX_CODE_BITS: u32 = 15;

fn malformed(msg: &str) -> UeError {
    UeError::UnsupportedCompression(format!("corrupt deflate stream: {msg}"))
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize, // byte position
    bits: u32,  // bit accumulator, LSB-first
    nbits: u32, // valid bits in accumulator
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        BitReader {
            data,
            pos: 0,
            bits: 0,
            nbits: 0,
        }
    }

    fn read_bits(&mut self, count: u32) -> Result<u32> {
        while self.nbits < count {
            if self.pos >= self.data.len() {
                return Err(malformed("input exhausted"));
            }
            self.bits |= (self.data[self.pos] as u32) << self.nbits;
            self.pos += 1;
            self.nbits += 8;
        }
        let value = self.bits & ((1u32 << count) - 1);
        self.bits >>= count;
        self.nbits -= count;
        Ok(value)
    }

    fn align_byte(&mut self) {
        let drop = self.nbits % 8;
        self.bits >>= drop;
        self.nbits -= drop;
    }
}

/// Canonical Huffman decoder over code lengths.
struct Huffman {
    // counts per code length, then symbols sorted by (length, symbol)
    counts: [u16; (MAX_CODE_BITS + 1) as usize],
    symbols: Vec<u16>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Result<Huffman> {
        let mut counts = [0u16; (MAX_CODE_BITS + 1) as usize];
        for &len in lengths {
            if len as u32 > MAX_CODE_BITS {
                return Err(malformed("code length over 15"));
            }
            counts[len as usize] += 1;
        }
        counts[0] = 0;
        // Over-subscription check (incomplete codes are allowed
        // only for the single-code and empty cases zlib emits).
        let mut left: i32 = 1;
        for &count in counts.iter().skip(1) {
            left <<= 1;
            left -= count as i32;
            if left < 0 {
                return Err(malformed("over-subscribed huffman code"));
            }
        }
        let mut offsets = [0u16; (MAX_CODE_BITS + 1) as usize];
        for len in 1..MAX_CODE_BITS as usize {
            offsets[len + 1] = offsets[len] + counts[len];
        }
        let total: usize = counts.iter().map(|&c| c as usize).sum();
        let mut symbols = vec![0u16; total];
        for (sym, &len) in lengths.iter().enumerate() {
            if len != 0 {
                symbols[offsets[len as usize] as usize] = sym as u16;
                offsets[len as usize] += 1;
            }
        }
        Ok(Huffman { counts, symbols })
    }

    fn decode(&self, reader: &mut BitReader<'_>) -> Result<u16> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for &count16 in self.counts.iter().skip(1) {
            code |= reader.read_bits(1)? as i32;
            let count = count16 as i32;
            if code - count < first {
                return Ok(self.symbols[(index + (code - first)) as usize]);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(malformed("invalid huffman code"))
    }
}

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

fn inflate_block(
    reader: &mut BitReader<'_>,
    out: &mut Vec<u8>,
    expected: usize,
    lit: &Huffman,
    dist: &Huffman,
) -> Result<bool> {
    loop {
        let sym = lit.decode(reader)?;
        match sym {
            0..=255 => {
                out.push(sym as u8);
                if out.len() > expected {
                    return Err(malformed("output exceeds declared size"));
                }
            }
            256 => return Ok(true),
            257..=285 => {
                let idx = (sym - 257) as usize;
                if idx >= LENGTH_BASE.len() {
                    return Err(malformed("length symbol over 285"));
                }
                let length =
                    LENGTH_BASE[idx] as usize + reader.read_bits(LENGTH_EXTRA[idx])? as usize;
                let dsym = dist.decode(reader)?;
                if dsym as usize >= DIST_BASE.len() {
                    return Err(malformed("distance symbol over 29"));
                }
                let distance = DIST_BASE[dsym as usize] as usize
                    + reader.read_bits(DIST_EXTRA[dsym as usize])? as usize;
                if distance > out.len() {
                    return Err(malformed("distance reaches before output start"));
                }
                if out.len() + length > expected {
                    return Err(malformed("output exceeds declared size"));
                }
                let start = out.len() - distance;
                for i in 0..length {
                    let byte = out[start + i];
                    out.push(byte);
                }
            }
            _ => return Err(malformed("literal/length symbol over 285")),
        }
    }
}

fn inflate(data: &[u8], expected: usize) -> Result<Vec<u8>> {
    let mut reader = BitReader::new(data);
    let mut out: Vec<u8> = Vec::with_capacity(expected);
    loop {
        let bfinal = reader.read_bits(1)?;
        let btype = reader.read_bits(2)?;
        match btype {
            0 => {
                reader.align_byte();
                let len_bytes = take_bytes(&mut reader, 4)?;
                let len = u16::from_le_bytes([len_bytes[0], len_bytes[1]]) as usize;
                let nlen = u16::from_le_bytes([len_bytes[2], len_bytes[3]]) as usize;
                if len != (!nlen & 0xFFFF) {
                    return Err(malformed("stored block LEN/NLEN mismatch"));
                }
                let stored = take_bytes(&mut reader, len)?;
                if out.len() + len > expected {
                    return Err(malformed("output exceeds declared size"));
                }
                out.extend_from_slice(&stored);
            }
            1 => {
                let mut lit_lengths = [0u8; 288];
                for (i, len) in lit_lengths.iter_mut().enumerate() {
                    *len = if i < 144 {
                        8
                    } else if i < 256 {
                        9
                    } else if i < 280 {
                        7
                    } else {
                        8
                    };
                }
                let lit = Huffman::new(&lit_lengths)?;
                let dist = Huffman::new(&[5u8; 30])?;
                inflate_block(&mut reader, &mut out, expected, &lit, &dist)?;
            }
            2 => {
                let hlit = reader.read_bits(5)? as usize + 257;
                let hdist = reader.read_bits(5)? as usize + 1;
                let hclen = reader.read_bits(4)? as usize + 4;
                if hlit > 288 || hdist > 32 {
                    return Err(malformed("dynamic table counts over bounds"));
                }
                const ORDER: [usize; 19] = [
                    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                ];
                let mut code_lengths = [0u8; 19];
                for i in 0..hclen {
                    code_lengths[ORDER[i]] = reader.read_bits(3)? as u8;
                }
                let code_huff = Huffman::new(&code_lengths)?;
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
                                return Err(malformed("repeat with no previous length"));
                            }
                            let prev = lengths[i - 1];
                            let repeat = 3 + reader.read_bits(2)? as usize;
                            if i + repeat > total {
                                return Err(malformed("repeat overruns length table"));
                            }
                            for _ in 0..repeat {
                                lengths[i] = prev;
                                i += 1;
                            }
                        }
                        17 => {
                            let repeat = 3 + reader.read_bits(3)? as usize;
                            if i + repeat > total {
                                return Err(malformed("zero repeat overruns length table"));
                            }
                            i += repeat;
                        }
                        18 => {
                            let repeat = 11 + reader.read_bits(7)? as usize;
                            if i + repeat > total {
                                return Err(malformed("zero repeat overruns length table"));
                            }
                            i += repeat;
                        }
                        _ => return Err(malformed("bad code-length symbol")),
                    }
                }
                if lengths[256] == 0 {
                    return Err(malformed("missing end-of-block code"));
                }
                let lit = Huffman::new(&lengths[..hlit])?;
                let dist = Huffman::new(&lengths[hlit..])?;
                inflate_block(&mut reader, &mut out, expected, &lit, &dist)?;
            }
            _ => return Err(malformed("reserved block type 3")),
        }
        if bfinal == 1 {
            break;
        }
    }
    if out.len() != expected {
        return Err(malformed("output size differs from declared size"));
    }
    Ok(out)
}

/// Pull whole bytes out of the bit reader (it must be byte
/// aligned, or holding only whole bytes).
fn take_bytes(reader: &mut BitReader<'_>, count: usize) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push(reader.read_bits(8)? as u8);
    }
    Ok(out)
}

pub fn adler32(data: &[u8]) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for chunk in data.chunks(5552) {
        for &byte in chunk {
            a += byte as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB88320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

pub fn decompress_zlib(data: &[u8], expected: usize) -> Result<Vec<u8>> {
    if data.len() < 2 + 4 {
        return Err(malformed("zlib stream too short"));
    }
    let cmf = data[0];
    if cmf & 0x0F != 8 {
        return Err(malformed("zlib compression method is not deflate"));
    }
    if (data[0] as u32 * 256 + data[1] as u32) % 31 != 0 {
        return Err(malformed("zlib header check failed"));
    }
    if data[1] & 0x20 != 0 {
        return Err(malformed("zlib preset dictionary not supported"));
    }
    let out = inflate(&data[2..data.len() - 4], expected)?;
    let stored = u32::from_be_bytes([
        data[data.len() - 4],
        data[data.len() - 3],
        data[data.len() - 2],
        data[data.len() - 1],
    ]);
    if adler32(&out) != stored {
        return Err(malformed("zlib adler32 mismatch"));
    }
    Ok(out)
}

pub fn decompress_gzip(data: &[u8], expected: usize) -> Result<Vec<u8>> {
    if data.len() < 18 {
        return Err(malformed("gzip stream too short"));
    }
    if data[0] != 0x1F || data[1] != 0x8B {
        return Err(malformed("gzip magic missing"));
    }
    if data[2] != 8 {
        return Err(malformed("gzip method is not deflate"));
    }
    let flg = data[3];
    let mut pos = 10;
    if flg & 0x04 != 0 {
        // FEXTRA
        if pos + 2 > data.len() {
            return Err(malformed("gzip FEXTRA truncated"));
        }
        let xlen = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
        pos += 2 + xlen;
    }
    if flg & 0x08 != 0 {
        // FNAME, zero-terminated
        while pos < data.len() && data[pos] != 0 {
            pos += 1;
        }
        pos += 1;
    }
    if flg & 0x10 != 0 {
        // FCOMMENT
        while pos < data.len() && data[pos] != 0 {
            pos += 1;
        }
        pos += 1;
    }
    if flg & 0x02 != 0 {
        pos += 2; // FHCRC
    }
    if pos > data.len() || data.len() - pos < 8 {
        return Err(malformed("gzip body truncated"));
    }
    let out = inflate(&data[pos..data.len() - 8], expected)?;
    let tail = &data[data.len() - 8..];
    let stored_crc = u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]);
    let stored_len = u32::from_le_bytes([tail[4], tail[5], tail[6], tail[7]]);
    if crc32(&out) != stored_crc {
        return Err(malformed("gzip crc32 mismatch"));
    }
    if stored_len != out.len() as u32 {
        return Err(malformed("gzip ISIZE mismatch"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
            .collect()
    }

    fn payload() -> Vec<u8> {
        let mut p = b"The quick brown fox jumps over the lazy dog. ".repeat(40);
        for _ in 0..4 {
            p.extend(0..=255u8);
        }
        p
    }

    // Fixtures generated with Python zlib/gzip on primo
    // (2026-12-27) over payload() above; payload sha1
    // 8e04c159aee2a1df15c0c9058e8bd3a32c4e9cd9, length 2824.
    const ZLIB_HEX: &str = "78da0bc94855282ccd4cce56482aca2fcf5348cbaf50c82acd2d2856c82f4b2d5228014ae72456552aa4e4a7eb29848c2a1e553caa7854f1a8e251c5c34b31032313330b2b1b3b072717370f2f1fbf80a090b088a898b884a494b48cac9cbc82a292b28aaa9aba86a696b68eae9ebe81a191b189a999b985a595b58dad9dbd83a393b38bab9bbb87a797b78faf9f7f4060507048685878446454744c6c5c7c426252724a6a5a7a466656764e6e5e7e4161517149695979456555754d6d5d7d436353734b6b5b7b476757774f6f5fff848993264f993a6dfa8c99b366cf993b6ffe82858b162f59ba6cf98a95ab56af59bb6efd868d9b366fd9ba6dfb8e9dbb76efd9bb6fff8183870e1f397aecf88993a74e9f397beefc858b972e5fb97aedfa8d9bb76edfb97beffe83878f1e3f79faecf98b97af5ebf79fbeefd878f9f3e7ff9faedfb8f9fbf7efff9fbefffa8ff47fd3f92fd0f0064598455";
    const GZIP_FULL: &str = "1f8b08000000000002ff0bc94855282ccd4cce56482aca2fcf5348cbaf50c82acd2d2856c82f4b2d5228014ae72456552aa4e4a7eb29848c2a1e553caa7854f1a8e251c5c34b31032313330b2b1b3b072717370f2f1fbf80a090b088a898b884a494b48cac9cbc82a292b28aaa9aba86a696b68eae9ebe81a191b189a999b985a595b58dad9dbd83a393b38bab9bbb87a797b78faf9f7f4060507048685878446454744c6c5c7c426252724a6a5a7a466656764e6e5e7e4161517149695979456555754d6d5d7d436353734b6b5b7b476757774f6f5fff848993264f993a6dfa8c99b366cf993b6ffe82858b162f59ba6cf98a95ab56af59bb6efd868d9b366fd9ba6dfb8e9dbb76efd9bb6fff8183870e1f397aecf88993a74e9f397beefc858b972e5fb97aedfa8d9bb76edfb97beffe83878f1e3f79faecf98b97af5ebf79fbeefd878f9f3e7ff9faedfb8f9fbf7efff9fbefffa8ff47fd3f92fd0f00794933b1080b0000";
    const ZLIB_STORED_HEX: &str =
        "7801011900e6ff73746f7265642d626c6f636b2074657374207061796c6f61647edf09b4";

    #[test]
    fn zlib_dynamic_round_trip() {
        let out = decompress_zlib(&unhex(ZLIB_HEX), 2824).expect("zlib decode");
        assert_eq!(out, payload());
        assert_eq!(
            crate::sha1::sha1_hex(&out),
            "8e04c159aee2a1df15c0c9058e8bd3a32c4e9cd9"
        );
    }

    #[test]
    fn gzip_round_trip() {
        let out = decompress_gzip(&unhex(GZIP_FULL), 2824).expect("gzip decode");
        assert_eq!(out, payload());
    }

    #[test]
    fn zlib_stored_block() {
        let out = decompress_zlib(&unhex(ZLIB_STORED_HEX), 25).expect("stored decode");
        assert_eq!(out, b"stored-block test payload");
    }

    #[test]
    fn wrong_expected_size_refused() {
        assert!(decompress_zlib(&unhex(ZLIB_HEX), 100).is_err());
        assert!(decompress_zlib(&unhex(ZLIB_HEX), 9999).is_err());
    }

    #[test]
    fn truncated_and_corrupt_refused() {
        let good = unhex(ZLIB_HEX);
        assert!(decompress_zlib(&good[..good.len() / 2], 2824).is_err());
        let mut bad = good.clone();
        bad[10] ^= 0xFF;
        assert!(decompress_zlib(&bad, 2824).is_err());
        assert!(decompress_zlib(&[], 0).is_err());
        assert!(decompress_gzip(&unhex(ZLIB_HEX), 2824).is_err());
    }

    #[test]
    fn checksums() {
        assert_eq!(adler32(b"Wikipedia"), 0x11E60398);
        assert_eq!(crc32(b"123456789"), 0xCBF43926);
    }
}
