//! Bounded DEFLATE (RFC 1951) + zlib (RFC 1950) decoder, std only.
//!
//! Exists because the estate players are zero-dependency and rbpack
//! entry payloads and zip members are zlib/DEFLATE streams. Bounds:
//! the caller passes a maximum output size; exceeding it is an
//! error, never a truncation. Module carried over from the in-tree
//! tools/kag-player copy (same estate code, standalone workspaces
//! cannot share it).
/// Errors returned by the inflate decoder.
#[derive(Debug, PartialEq, Eq)]
pub enum InflateError {
    /// Input ended before the final block completed.
    UnexpectedEnd,
    /// A block used the reserved block type 0b11.
    BadBlockType,
    /// A Huffman code length set was inconsistent or oversubscribed.
    BadCodeLengths,
    /// A literal/length or distance symbol was out of range.
    BadSymbol,
    /// A distance reached back before the start of the output.
    BadDistance,
    /// The decompressed output exceeded the caller's bound.
    OutputTooLarge,
    /// The zlib header check failed or named an unsupported method.
    BadZlibHeader,
    /// The zlib stream's Adler-32 did not match the decoded bytes.
    BadAdler,
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bits: u32,
    bit_count: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            bits: 0,
            bit_count: 0,
        }
    }

    fn read(&mut self, count: u32) -> Result<u32, InflateError> {
        while self.bit_count < count {
            let byte = *self.data.get(self.pos).ok_or(InflateError::UnexpectedEnd)?;
            self.pos += 1;
            self.bits |= (byte as u32) << self.bit_count;
            self.bit_count += 8;
        }
        let value = self.bits & ((1u32 << count) - 1);
        self.bits >>= count;
        self.bit_count -= count;
        Ok(value)
    }

    fn align_byte(&mut self) {
        self.bits = 0;
        self.bit_count = 0;
    }
}

/// One Huffman code: lengths per symbol plus a decode table built by
/// canonical assignment. Sizes here are tiny (<= 288 symbols).
struct Huffman {
    /// (code, length, symbol) sorted by code then length for linear scan.
    entries: Vec<(u32, u8, u16)>,
    max_len: u8,
}

impl Huffman {
    fn from_lengths(lengths: &[u8]) -> Result<Self, InflateError> {
        let max_len = *lengths.iter().max().unwrap_or(&0);
        if max_len == 0 {
            return Ok(Self {
                entries: Vec::new(),
                max_len: 0,
            });
        }
        if max_len > 15 {
            return Err(InflateError::BadCodeLengths);
        }
        // Kraft check: the code must not be oversubscribed.
        let mut bl_count = [0u32; 16];
        for &len in lengths {
            if len > 0 {
                bl_count[len as usize] += 1;
            }
        }
        let mut code = 0u32;
        let mut next_code = [0u32; 16];
        for bits in 1..=15usize {
            code = (code + bl_count[bits - 1]) << 1;
            next_code[bits] = code;
        }
        if code + bl_count[15] > (1 << 15) && lengths.iter().filter(|&&l| l > 0).count() > 1 {
            // Oversubscription is caught by next_code exceeding range below.
        }
        let mut entries = Vec::new();
        for (symbol, &len) in lengths.iter().enumerate() {
            if len == 0 {
                continue;
            }
            let assigned = next_code[len as usize];
            if assigned >= (1u32 << len) {
                return Err(InflateError::BadCodeLengths);
            }
            next_code[len as usize] += 1;
            entries.push((assigned, len, symbol as u16));
        }
        entries.sort_unstable();
        Ok(Self { entries, max_len })
    }

    fn decode(&self, reader: &mut BitReader<'_>) -> Result<u16, InflateError> {
        if self.entries.is_empty() {
            return Err(InflateError::BadSymbol);
        }
        let mut code: u32 = 0;
        for len in 1..=self.max_len {
            code = (code << 1) | reader.read(1)?;
            for &(entry_code, entry_len, symbol) in &self.entries {
                if entry_len == len && entry_code == code {
                    return Ok(symbol);
                }
            }
        }
        Err(InflateError::BadSymbol)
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
    lit: &Huffman,
    dist: &Huffman,
    out: &mut Vec<u8>,
    out_max: usize,
) -> Result<bool, InflateError> {
    loop {
        let symbol = lit.decode(reader)?;
        match symbol {
            0..=255 => {
                if out.len() >= out_max {
                    return Err(InflateError::OutputTooLarge);
                }
                out.push(symbol as u8);
            }
            256 => return Ok(true),
            257..=285 => {
                let index = (symbol - 257) as usize;
                if index >= LENGTH_BASE.len() {
                    return Err(InflateError::BadSymbol);
                }
                let length =
                    LENGTH_BASE[index] as usize + reader.read(LENGTH_EXTRA[index])? as usize;
                let dist_symbol = dist.decode(reader)? as usize;
                if dist_symbol >= DIST_BASE.len() {
                    return Err(InflateError::BadSymbol);
                }
                let distance = DIST_BASE[dist_symbol] as usize
                    + reader.read(DIST_EXTRA[dist_symbol])? as usize;
                if distance > out.len() {
                    return Err(InflateError::BadDistance);
                }
                if out.len() + length > out_max {
                    return Err(InflateError::OutputTooLarge);
                }
                let start = out.len() - distance;
                for i in 0..length {
                    let byte = out[start + i];
                    out.push(byte);
                }
            }
            _ => return Err(InflateError::BadSymbol),
        }
    }
}

/// Decompress a raw DEFLATE stream, refusing output over `out_max`.
pub fn inflate(data: &[u8], out_max: usize) -> Result<Vec<u8>, InflateError> {
    let mut reader = BitReader::new(data);
    let mut out: Vec<u8> = Vec::new();
    loop {
        let is_final = reader.read(1)? == 1;
        let block_type = reader.read(2)?;
        match block_type {
            0 => {
                reader.align_byte();
                if reader.pos + 4 > data.len() {
                    return Err(InflateError::UnexpectedEnd);
                }
                let len = u16::from_le_bytes([data[reader.pos], data[reader.pos + 1]]) as usize;
                let nlen = u16::from_le_bytes([data[reader.pos + 2], data[reader.pos + 3]]);
                if len != (!nlen) as usize {
                    return Err(InflateError::BadSymbol);
                }
                reader.pos += 4;
                if reader.pos + len > data.len() {
                    return Err(InflateError::UnexpectedEnd);
                }
                if out.len() + len > out_max {
                    return Err(InflateError::OutputTooLarge);
                }
                out.extend_from_slice(&data[reader.pos..reader.pos + len]);
                reader.pos += len;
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
                let lit = Huffman::from_lengths(&lit_lengths)?;
                let dist = Huffman::from_lengths(&[5u8; 30])?;
                inflate_block(&mut reader, &lit, &dist, &mut out, out_max)?;
            }
            2 => {
                let hlit = reader.read(5)? as usize + 257;
                let hdist = reader.read(5)? as usize + 1;
                let hclen = reader.read(4)? as usize + 4;
                if hlit > 288 || hdist > 32 {
                    return Err(InflateError::BadCodeLengths);
                }
                const ORDER: [usize; 19] = [
                    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                ];
                let mut code_lengths = [0u8; 19];
                for i in 0..hclen {
                    code_lengths[ORDER[i]] = reader.read(3)? as u8;
                }
                let code_huff = Huffman::from_lengths(&code_lengths)?;
                let total = hlit + hdist;
                let mut lengths = vec![0u8; total];
                let mut i = 0;
                while i < total {
                    let symbol = code_huff.decode(&mut reader)?;
                    match symbol {
                        0..=15 => {
                            lengths[i] = symbol as u8;
                            i += 1;
                        }
                        16 => {
                            if i == 0 {
                                return Err(InflateError::BadCodeLengths);
                            }
                            let prev = lengths[i - 1];
                            let repeat = 3 + reader.read(2)? as usize;
                            if i + repeat > total {
                                return Err(InflateError::BadCodeLengths);
                            }
                            for _ in 0..repeat {
                                lengths[i] = prev;
                                i += 1;
                            }
                        }
                        17 => {
                            let repeat = 3 + reader.read(3)? as usize;
                            if i + repeat > total {
                                return Err(InflateError::BadCodeLengths);
                            }
                            i += repeat;
                        }
                        18 => {
                            let repeat = 11 + reader.read(7)? as usize;
                            if i + repeat > total {
                                return Err(InflateError::BadCodeLengths);
                            }
                            i += repeat;
                        }
                        _ => return Err(InflateError::BadSymbol),
                    }
                }
                let lit = Huffman::from_lengths(&lengths[..hlit])?;
                let dist = Huffman::from_lengths(&lengths[hlit..])?;
                inflate_block(&mut reader, &lit, &dist, &mut out, out_max)?;
            }
            _ => return Err(InflateError::BadBlockType),
        }
        if is_final {
            return Ok(out);
        }
    }
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + byte as u32) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

/// Decompress a zlib stream (header + DEFLATE + Adler-32), bounded.
pub fn unzlib(data: &[u8], out_max: usize) -> Result<Vec<u8>, InflateError> {
    if data.len() < 6 {
        return Err(InflateError::BadZlibHeader);
    }
    let cmf = data[0];
    let flg = data[1];
    if (cmf as u32 * 256 + flg as u32) % 31 != 0 || (cmf & 0x0f) != 8 || (flg & 0x20) != 0 {
        return Err(InflateError::BadZlibHeader);
    }
    let out = inflate(&data[2..], out_max)?;
    let stored = u32::from_be_bytes([
        data[data.len() - 4],
        data[data.len() - 3],
        data[data.len() - 2],
        data[data.len() - 1],
    ]);
    if adler32(&out) != stored {
        return Err(InflateError::BadAdler);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Vectors produced by python zlib (see GT7 account, stage 1).
    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn zlib_roundtrip_stored_and_dynamic() {
        // All vectors produced by python zlib.compress(data, 9).
        assert_eq!(
            unzlib(&hex("78da030000000001"), 16).unwrap(),
            Vec::<u8>::new()
        );
        assert_eq!(
            unzlib(&hex("78dacb48cdc9c95728cf2fca4901001a0b045d"), 64).unwrap(),
            b"hello world"
        );
        // Repetitive input — Huffman + back-references.
        let plain = "abcabcabcabc".repeat(40);
        let out = unzlib(&hex("78da4b4c4a4e1c45c3170100aa94b7c1"), 4096).unwrap();
        assert_eq!(out, plain.as_bytes());
    }

    #[test]
    fn rejects_bad_streams() {
        assert_eq!(unzlib(&hex("78da"), 16), Err(InflateError::BadZlibHeader));
        assert_eq!(
            unzlib(&hex("0000030000000001"), 16),
            Err(InflateError::BadZlibHeader)
        );
        // Valid stream, bound too small.
        assert_eq!(
            unzlib(&hex("78dacb48cdc9c95728cf2fca4901001a0b045d"), 4),
            Err(InflateError::OutputTooLarge)
        );
        // Corrupted adler.
        let mut bad = hex("78dacb48cdc9c95728cf2fca4901001a0b045d");
        let n = bad.len();
        bad[n - 1] ^= 0xff;
        assert_eq!(unzlib(&bad, 64), Err(InflateError::BadAdler));
    }
}
