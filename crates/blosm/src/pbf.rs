//! OSM PBF decoding (part of `osm-record`, BLOSM-READ §4.1): blob
//! framing, a bounded protobuf wire reader, a bounded DEFLATE
//! decoder for zlib-compressed blobs, and the OSM schema subset
//! (header block, dense nodes, ways, relations).
//!
//! Zero-dependency by design: the vendored Python protobuf runtime
//! is replaced by behaviour parity, not code (§7.1). All input is
//! treated as hostile: every length is checked, every decode is
//! bounded by named caps, and malformed data yields a typed error,
//! never a panic.

use crate::osm_model::{MemberKind, MemberRec, NodeRec, OsmId, RelationRec, Tags, WayRec};

/// Maximum accepted input size for one PBF file, bytes.
pub const PBF_INPUT_BYTES_MAX: usize = 512 * 1024 * 1024;
/// Maximum decompressed size of one blob, bytes (zip-bomb guard).
pub const BLOB_OUTPUT_BYTES_MAX: usize = 256 * 1024 * 1024;
/// Maximum records emitted from one file.
pub const PBF_RECORDS_MAX: usize = 64_000_000;
/// Maximum string-table entries in one primitive block.
pub const STRING_TABLE_MAX: usize = 1_000_000;

/// A typed PBF failure. Bounded context only; no payload echo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PbfError {
    Truncated,
    InputTooLarge,
    OutputTooLarge,
    BadVarint,
    BadWireType(u32),
    BadZlib,
    BadDeflate,
    BadBlobHeader,
    UnknownRequiredFeature(String),
    StringIndexOutOfRange(u32),
    RecordLimitExceeded,
    InvalidUtf8,
}

impl std::fmt::Display for PbfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PbfError::Truncated => write!(f, "pbf: truncated input"),
            PbfError::InputTooLarge => write!(f, "pbf: input exceeds size cap"),
            PbfError::OutputTooLarge => write!(f, "pbf: blob exceeds decompressed size cap"),
            PbfError::BadVarint => write!(f, "pbf: malformed varint"),
            PbfError::BadWireType(w) => write!(f, "pbf: unsupported wire type {w}"),
            PbfError::BadZlib => write!(f, "pbf: malformed zlib stream"),
            PbfError::BadDeflate => write!(f, "pbf: malformed deflate stream"),
            PbfError::BadBlobHeader => write!(f, "pbf: malformed blob header"),
            PbfError::UnknownRequiredFeature(name) => {
                write!(f, "pbf: unknown required feature {name}")
            }
            PbfError::StringIndexOutOfRange(i) => {
                write!(f, "pbf: string table index {i} out of range")
            }
            PbfError::RecordLimitExceeded => write!(f, "pbf: record limit exceeded"),
            PbfError::InvalidUtf8 => write!(f, "pbf: invalid utf-8 in string table"),
        }
    }
}

impl std::error::Error for PbfError {}

type PbfResult<T> = Result<T, PbfError>;

// ---------------------------------------------------------------------------
// Protobuf wire reader
// ---------------------------------------------------------------------------

/// A cursor over one protobuf message.
#[derive(Debug, Clone)]
pub struct Wire<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Wire<'a> {
    pub fn new(buf: &'a [u8]) -> Wire<'a> {
        Wire { buf, pos: 0 }
    }

    pub fn is_done(&self) -> bool {
        self.pos >= self.buf.len()
    }

    pub fn varint(&mut self) -> PbfResult<u64> {
        let mut value: u64 = 0;
        let mut shift = 0u32;
        loop {
            if self.pos >= self.buf.len() {
                return Err(PbfError::Truncated);
            }
            let byte = self.buf[self.pos];
            self.pos += 1;
            if shift >= 64 {
                return Err(PbfError::BadVarint);
            }
            value |= ((byte & 0x7f) as u64) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
            shift += 7;
            if shift > 70 {
                return Err(PbfError::BadVarint);
            }
        }
    }

    pub fn zigzag(&mut self) -> PbfResult<i64> {
        let v = self.varint()?;
        Ok(((v >> 1) as i64) ^ -((v & 1) as i64))
    }

    /// The next field's `(field_number, wire_type)`; `None` at end.
    pub fn next_field(&mut self) -> PbfResult<Option<(u32, u32)>> {
        if self.is_done() {
            return Ok(None);
        }
        let key = self.varint()?;
        let field = u32::try_from(key >> 3).map_err(|_| PbfError::BadVarint)?;
        Ok(Some((field, (key & 7) as u32)))
    }

    /// A length-delimited field's bytes.
    pub fn bytes(&mut self) -> PbfResult<&'a [u8]> {
        let len = usize::try_from(self.varint()?).map_err(|_| PbfError::OutputTooLarge)?;
        let end = self.pos.checked_add(len).ok_or(PbfError::Truncated)?;
        if end > self.buf.len() {
            return Err(PbfError::Truncated);
        }
        let out = &self.buf[self.pos..end];
        self.pos = end;
        Ok(out)
    }

    /// A packed repeated varint field (wire type 2) or a single
    /// varint (wire type 0), appended to `out`.
    pub fn packed_varints(&mut self, wire_type: u32, out: &mut Vec<u64>) -> PbfResult<()> {
        match wire_type {
            0 => {
                out.push(self.varint()?);
                Ok(())
            }
            2 => {
                let data = self.bytes()?;
                let mut inner = Wire::new(data);
                while !inner.is_done() {
                    out.push(inner.varint()?);
                }
                Ok(())
            }
            other => Err(PbfError::BadWireType(other)),
        }
    }

    /// A packed repeated zigzag field, appended to `out`.
    pub fn packed_zigzags(&mut self, wire_type: u32, out: &mut Vec<i64>) -> PbfResult<()> {
        let mut raw = Vec::new();
        self.packed_varints(wire_type, &mut raw)?;
        for v in raw {
            out.push(((v >> 1) as i64) ^ -((v & 1) as i64));
        }
        Ok(())
    }

    /// Skip one field of the given wire type.
    pub fn skip(&mut self, wire_type: u32) -> PbfResult<()> {
        match wire_type {
            0 => {
                self.varint()?;
            }
            1 => {
                let end = self.pos.checked_add(8).ok_or(PbfError::Truncated)?;
                if end > self.buf.len() {
                    return Err(PbfError::Truncated);
                }
                self.pos = end;
            }
            2 => {
                self.bytes()?;
            }
            5 => {
                let end = self.pos.checked_add(4).ok_or(PbfError::Truncated)?;
                if end > self.buf.len() {
                    return Err(PbfError::Truncated);
                }
                self.pos = end;
            }
            other => return Err(PbfError::BadWireType(other)),
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// DEFLATE (RFC 1951) + zlib (RFC 1950), bounded
// ---------------------------------------------------------------------------

struct BitReader<'a> {
    buf: &'a [u8],
    byte_pos: usize,
    bit_pos: u32,
}

impl<'a> BitReader<'a> {
    fn new(buf: &'a [u8]) -> BitReader<'a> {
        BitReader {
            buf,
            byte_pos: 0,
            bit_pos: 0,
        }
    }

    fn bits(&mut self, count: u32) -> PbfResult<u32> {
        let mut value = 0u32;
        for i in 0..count {
            if self.byte_pos >= self.buf.len() {
                return Err(PbfError::BadDeflate);
            }
            let bit = (self.buf[self.byte_pos] >> self.bit_pos) & 1;
            value |= (bit as u32) << i;
            self.bit_pos += 1;
            if self.bit_pos == 8 {
                self.bit_pos = 0;
                self.byte_pos += 1;
            }
        }
        Ok(value)
    }

    fn align_byte(&mut self) {
        if self.bit_pos != 0 {
            self.bit_pos = 0;
            self.byte_pos += 1;
        }
    }
}

/// Canonical Huffman decoder built from code lengths.
struct Huffman {
    /// (code, length, symbol) sorted by (length, code).
    entries: Vec<(u32, u32, u16)>,
    max_len: u32,
}

impl Huffman {
    fn from_code_lengths(lengths: &[u8]) -> PbfResult<Huffman> {
        let max_len = lengths.iter().copied().max().unwrap_or(0) as u32;
        let mut bl_count = [0u32; 16];
        for &len in lengths {
            if len > 15 {
                return Err(PbfError::BadDeflate);
            }
            bl_count[len as usize] += 1;
        }
        bl_count[0] = 0;
        let mut next_code = [0u32; 16];
        let mut code = 0u32;
        for bits in 1..16 {
            code = (code + bl_count[bits - 1]) << 1;
            next_code[bits] = code;
        }
        let mut entries = Vec::new();
        for (symbol, &len) in lengths.iter().enumerate() {
            if len != 0 {
                let len = len as u32;
                let code = next_code[len as usize];
                next_code[len as usize] += 1;
                entries.push((code, len, symbol as u16));
            }
        }
        entries.sort_by_key(|&(code, len, _)| (len, code));
        Ok(Huffman { entries, max_len })
    }

    fn decode(&self, reader: &mut BitReader) -> PbfResult<u16> {
        let mut code = 0u32;
        let mut len = 0u32;
        while len < self.max_len {
            code = (code << 1) | reader.bits(1)?;
            len += 1;
            for &(entry_code, entry_len, symbol) in &self.entries {
                if entry_len == len && entry_code == code {
                    return Ok(symbol);
                }
            }
        }
        Err(PbfError::BadDeflate)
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
) -> PbfResult<bool> {
    loop {
        let symbol = lit.decode(reader)?;
        match symbol {
            0..=255 => {
                out.push(symbol as u8);
                if out.len() > BLOB_OUTPUT_BYTES_MAX {
                    return Err(PbfError::OutputTooLarge);
                }
            }
            256 => return Ok(true),
            257..=285 => {
                let idx = (symbol - 257) as usize;
                if idx >= LENGTH_BASE.len() {
                    return Err(PbfError::BadDeflate);
                }
                let length = LENGTH_BASE[idx] + reader.bits(LENGTH_EXTRA[idx])? as usize;
                let dist_symbol = dist.decode(reader)?;
                if dist_symbol as usize >= DIST_BASE.len() {
                    return Err(PbfError::BadDeflate);
                }
                let distance = DIST_BASE[dist_symbol as usize]
                    + reader.bits(DIST_EXTRA[dist_symbol as usize])? as usize;
                if distance > out.len() || distance == 0 {
                    return Err(PbfError::BadDeflate);
                }
                let start = out.len() - distance;
                for i in 0..length {
                    let byte = out[start + i];
                    out.push(byte);
                    if out.len() > BLOB_OUTPUT_BYTES_MAX {
                        return Err(PbfError::OutputTooLarge);
                    }
                }
            }
            _ => return Err(PbfError::BadDeflate),
        }
    }
}

/// Decompress a raw DEFLATE stream, bounded by `BLOB_OUTPUT_BYTES_MAX`.
pub fn inflate(data: &[u8]) -> PbfResult<Vec<u8>> {
    let mut reader = BitReader::new(data);
    let mut out = Vec::new();
    loop {
        let bfinal = reader.bits(1)?;
        let btype = reader.bits(2)?;
        match btype {
            0 => {
                reader.align_byte();
                if reader.byte_pos + 4 > reader.buf.len() {
                    return Err(PbfError::BadDeflate);
                }
                let len = u16::from_le_bytes([
                    reader.buf[reader.byte_pos],
                    reader.buf[reader.byte_pos + 1],
                ]) as usize;
                let nlen = u16::from_le_bytes([
                    reader.buf[reader.byte_pos + 2],
                    reader.buf[reader.byte_pos + 3],
                ]) as usize;
                if len != (!nlen & 0xffff) {
                    return Err(PbfError::BadDeflate);
                }
                reader.byte_pos += 4;
                let end = reader
                    .byte_pos
                    .checked_add(len)
                    .ok_or(PbfError::BadDeflate)?;
                if end > reader.buf.len() {
                    return Err(PbfError::BadDeflate);
                }
                out.extend_from_slice(&reader.buf[reader.byte_pos..end]);
                if out.len() > BLOB_OUTPUT_BYTES_MAX {
                    return Err(PbfError::OutputTooLarge);
                }
                reader.byte_pos = end;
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
                let lit = Huffman::from_code_lengths(&lit_lengths)?;
                let dist = Huffman::from_code_lengths(&[5u8; 30])?;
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
                let code_huff = Huffman::from_code_lengths(&code_lengths)?;
                let total = hlit + hdist;
                if total > 320 {
                    return Err(PbfError::BadDeflate);
                }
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
                                return Err(PbfError::BadDeflate);
                            }
                            let prev = lengths[i - 1];
                            let repeat = 3 + reader.bits(2)? as usize;
                            if i + repeat > total {
                                return Err(PbfError::BadDeflate);
                            }
                            for _ in 0..repeat {
                                lengths[i] = prev;
                                i += 1;
                            }
                        }
                        17 => {
                            let repeat = 3 + reader.bits(3)? as usize;
                            if i + repeat > total {
                                return Err(PbfError::BadDeflate);
                            }
                            i += repeat;
                        }
                        18 => {
                            let repeat = 11 + reader.bits(7)? as usize;
                            if i + repeat > total {
                                return Err(PbfError::BadDeflate);
                            }
                            i += repeat;
                        }
                        _ => return Err(PbfError::BadDeflate),
                    }
                }
                let lit = Huffman::from_code_lengths(&lengths[..hlit])?;
                let dist = Huffman::from_code_lengths(&lengths[hlit..])?;
                inflate_block(&mut reader, &lit, &dist, &mut out)?;
            }
            _ => return Err(PbfError::BadDeflate),
        }
        if bfinal == 1 {
            break;
        }
    }
    Ok(out)
}

/// Decompress a zlib stream (2-byte header + DEFLATE + Adler-32;
/// the checksum is not verified, matching a read-only consumer).
pub fn unzlib(data: &[u8]) -> PbfResult<Vec<u8>> {
    if data.len() < 2 {
        return Err(PbfError::BadZlib);
    }
    let cmf = data[0];
    if cmf & 0x0f != 8 {
        return Err(PbfError::BadZlib);
    }
    inflate(&data[2..])
}

// ---------------------------------------------------------------------------
// OSM PBF schema subset
// ---------------------------------------------------------------------------

/// One decoded record from a PBF file.
#[derive(Debug, Clone, PartialEq)]
pub enum PbfRecord {
    /// Header bounds in degrees: (min_lon, min_lat, max_lon, max_lat).
    Bounds {
        min_lon: f64,
        min_lat: f64,
        max_lon: f64,
        max_lat: f64,
    },
    Node(NodeRec),
    Way(WayRec),
    Relation(RelationRec),
}

/// The header block's replication timestamp, if declared
/// (`osmosis_replication_timestamp`, seconds).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplicationTimestamp(pub i64);

fn read_blob(data: &[u8]) -> PbfResult<Vec<u8>> {
    let mut wire = Wire::new(data);
    let mut raw: Option<&[u8]> = None;
    let mut zlib_data: Option<&[u8]> = None;
    let mut raw_size: Option<usize> = None;
    while let Some((field, wt)) = wire.next_field()? {
        match (field, wt) {
            (1, 2) => {
                raw_size =
                    Some(usize::try_from(wire.varint()?).map_err(|_| PbfError::BadBlobHeader)?);
            }
            (2, 2) => raw = Some(wire.bytes()?),
            (3, 2) => zlib_data = Some(wire.bytes()?),
            _ => wire.skip(wt)?,
        }
    }
    if let Some(raw) = raw {
        return Ok(raw.to_vec());
    }
    if let Some(zlib_data) = zlib_data {
        let out = unzlib(zlib_data)?;
        if let Some(expected) = raw_size
            && out.len() != expected
        {
            return Err(PbfError::BadBlobHeader);
        }
        return Ok(out);
    }
    Err(PbfError::BadBlobHeader)
}

fn read_blob_header(data: &[u8]) -> PbfResult<(String, usize)> {
    let mut wire = Wire::new(data);
    let mut blob_type: Option<String> = None;
    let mut data_size: Option<usize> = None;
    while let Some((field, wt)) = wire.next_field()? {
        match (field, wt) {
            (1, 2) => {
                let bytes = wire.bytes()?;
                blob_type =
                    Some(String::from_utf8(bytes.to_vec()).map_err(|_| PbfError::InvalidUtf8)?);
            }
            (3, 0) => {
                data_size =
                    Some(usize::try_from(wire.varint()?).map_err(|_| PbfError::BadBlobHeader)?);
            }
            _ => wire.skip(wt)?,
        }
    }
    match (blob_type, data_size) {
        (Some(t), Some(s)) => Ok((t, s)),
        _ => Err(PbfError::BadBlobHeader),
    }
}

fn parse_header_block(
    data: &[u8],
    records: &mut Vec<PbfRecord>,
) -> PbfResult<Option<ReplicationTimestamp>> {
    let mut wire = Wire::new(data);
    let mut timestamp = None;
    while let Some((field, wt)) = wire.next_field()? {
        match (field, wt) {
            (1, 2) => {
                // HeaderBBox: left=1, right=2, top=3, bottom=4 (sint64 nanodegrees).
                let mut bbox = Wire::new(wire.bytes()?);
                let (mut left, mut right, mut top, mut bottom) = (0i64, 0i64, 0i64, 0i64);
                while let Some((bf, bwt)) = bbox.next_field()? {
                    match (bf, bwt) {
                        (1, 0) => left = bbox.zigzag()?,
                        (2, 0) => right = bbox.zigzag()?,
                        (3, 0) => top = bbox.zigzag()?,
                        (4, 0) => bottom = bbox.zigzag()?,
                        _ => bbox.skip(bwt)?,
                    }
                }
                records.push(PbfRecord::Bounds {
                    min_lon: left as f64 / 1e9,
                    min_lat: bottom as f64 / 1e9,
                    max_lon: right as f64 / 1e9,
                    max_lat: top as f64 / 1e9,
                });
            }
            (4, 2) => {
                let bytes = wire.bytes()?;
                let feature =
                    String::from_utf8(bytes.to_vec()).map_err(|_| PbfError::InvalidUtf8)?;
                if feature != "OsmSchema-V0.6" && feature != "DenseNodes" {
                    return Err(PbfError::UnknownRequiredFeature(feature));
                }
            }
            (32, 0) => {
                timestamp = Some(ReplicationTimestamp(wire.varint()? as i64));
            }
            _ => wire.skip(wt)?,
        }
    }
    Ok(timestamp)
}

fn lookup(strings: &[String], index: u32) -> PbfResult<&str> {
    strings
        .get(index as usize)
        .map(String::as_str)
        .ok_or(PbfError::StringIndexOutOfRange(index))
}

fn tags_from(keys: &[u64], vals: &[u64], strings: &[String]) -> PbfResult<Tags> {
    let mut tags = Tags::new();
    for (k, v) in keys.iter().zip(vals.iter()) {
        let key = lookup(strings, u32::try_from(*k).map_err(|_| PbfError::BadVarint)?)?;
        let value = lookup(strings, u32::try_from(*v).map_err(|_| PbfError::BadVarint)?)?;
        tags.insert(key.to_string(), value.to_string());
    }
    Ok(tags)
}

fn parse_dense_nodes(
    data: &[u8],
    strings: &[String],
    granularity: i64,
    lat_offset: i64,
    lon_offset: i64,
    records: &mut Vec<PbfRecord>,
) -> PbfResult<()> {
    let mut wire = Wire::new(data);
    let mut ids: Vec<i64> = Vec::new();
    let mut lats: Vec<i64> = Vec::new();
    let mut lons: Vec<i64> = Vec::new();
    let mut keys_vals: Vec<i64> = Vec::new();
    while let Some((field, wt)) = wire.next_field()? {
        match (field, wt) {
            (1, _) => {
                let mut raw = Vec::new();
                wire.packed_varints(wt, &mut raw)?;
                let mut acc = ids.last().copied().unwrap_or(0);
                for v in raw {
                    acc += ((v >> 1) as i64) ^ -((v & 1) as i64);
                    ids.push(acc);
                }
            }
            (8, _) => {
                let mut raw = Vec::new();
                wire.packed_zigzags(wt, &mut raw)?;
                let mut acc = lats.last().copied().unwrap_or(0);
                for v in raw {
                    acc += v;
                    lats.push(acc);
                }
            }
            (9, _) => {
                let mut raw = Vec::new();
                wire.packed_zigzags(wt, &mut raw)?;
                let mut acc = lons.last().copied().unwrap_or(0);
                for v in raw {
                    acc += v;
                    lons.push(acc);
                }
            }
            (10, _) => {
                let mut raw = Vec::new();
                wire.packed_varints(wt, &mut raw)?;
                for v in raw {
                    keys_vals.push(v as i64);
                }
            }
            _ => wire.skip(wt)?,
        }
    }
    if ids.len() != lats.len() || ids.len() != lons.len() {
        return Err(PbfError::BadBlobHeader);
    }
    let mut kv_pos = 0usize;
    for i in 0..ids.len() {
        let mut tags = Tags::new();
        if !keys_vals.is_empty() {
            loop {
                if kv_pos >= keys_vals.len() {
                    return Err(PbfError::BadBlobHeader);
                }
                let k = keys_vals[kv_pos];
                kv_pos += 1;
                if k == 0 {
                    break;
                }
                if kv_pos >= keys_vals.len() {
                    return Err(PbfError::BadBlobHeader);
                }
                let v = keys_vals[kv_pos];
                kv_pos += 1;
                let key = lookup(strings, u32::try_from(k).map_err(|_| PbfError::BadVarint)?)?;
                let value = lookup(strings, u32::try_from(v).map_err(|_| PbfError::BadVarint)?)?;
                tags.insert(key.to_string(), value.to_string());
            }
        }
        let lat = 1e-9 * (lat_offset + granularity * lats[i]) as f64;
        let lon = 1e-9 * (lon_offset + granularity * lons[i]) as f64;
        records.push(PbfRecord::Node(NodeRec {
            id: ids[i],
            lat,
            lon,
            tags,
        }));
        if records.len() > PBF_RECORDS_MAX {
            return Err(PbfError::RecordLimitExceeded);
        }
    }
    Ok(())
}

fn parse_way(data: &[u8], strings: &[String], records: &mut Vec<PbfRecord>) -> PbfResult<()> {
    let mut wire = Wire::new(data);
    let mut id: OsmId = 0;
    let mut keys: Vec<u64> = Vec::new();
    let mut vals: Vec<u64> = Vec::new();
    let mut refs: Vec<OsmId> = Vec::new();
    while let Some((field, wt)) = wire.next_field()? {
        match (field, wt) {
            (1, 0) => id = wire.varint()? as OsmId,
            (2, _) => wire.packed_varints(wt, &mut keys)?,
            (3, _) => wire.packed_varints(wt, &mut vals)?,
            (8, _) => {
                let mut raw = Vec::new();
                wire.packed_zigzags(wt, &mut raw)?;
                let mut acc = refs.last().copied().unwrap_or(0);
                for v in raw {
                    acc += v;
                    refs.push(acc);
                }
            }
            _ => wire.skip(wt)?,
        }
    }
    let tags = tags_from(&keys, &vals, strings)?;
    records.push(PbfRecord::Way(WayRec { id, refs, tags }));
    Ok(())
}

fn parse_relation(data: &[u8], strings: &[String], records: &mut Vec<PbfRecord>) -> PbfResult<()> {
    let mut wire = Wire::new(data);
    let mut id: OsmId = 0;
    let mut keys: Vec<u64> = Vec::new();
    let mut vals: Vec<u64> = Vec::new();
    let mut roles: Vec<u64> = Vec::new();
    let mut memids: Vec<OsmId> = Vec::new();
    let mut types: Vec<u64> = Vec::new();
    while let Some((field, wt)) = wire.next_field()? {
        match (field, wt) {
            (1, 0) => id = wire.varint()? as OsmId,
            (2, _) => wire.packed_varints(wt, &mut keys)?,
            (3, _) => wire.packed_varints(wt, &mut vals)?,
            (8, _) => wire.packed_varints(wt, &mut roles)?,
            (9, _) => {
                let mut raw = Vec::new();
                wire.packed_zigzags(wt, &mut raw)?;
                let mut acc = memids.last().copied().unwrap_or(0);
                for v in raw {
                    acc += v;
                    memids.push(acc);
                }
            }
            (10, _) => wire.packed_varints(wt, &mut types)?,
            _ => wire.skip(wt)?,
        }
    }
    if roles.len() != memids.len() || roles.len() != types.len() {
        return Err(PbfError::BadBlobHeader);
    }
    let tags = tags_from(&keys, &vals, strings)?;
    let mut members = Vec::with_capacity(roles.len());
    for i in 0..roles.len() {
        let kind = match types[i] {
            0 => MemberKind::Node,
            1 => MemberKind::Way,
            2 => MemberKind::Relation,
            _ => return Err(PbfError::BadBlobHeader),
        };
        let role = lookup(
            strings,
            u32::try_from(roles[i]).map_err(|_| PbfError::BadVarint)?,
        )?;
        members.push(MemberRec {
            kind,
            ref_id: memids[i],
            role: role.to_string(),
        });
    }
    records.push(PbfRecord::Relation(RelationRec { id, members, tags }));
    Ok(())
}

fn parse_primitive_block(data: &[u8], records: &mut Vec<PbfRecord>) -> PbfResult<()> {
    let mut wire = Wire::new(data);
    let mut strings: Vec<String> = Vec::new();
    let mut groups: Vec<&[u8]> = Vec::new();
    let mut granularity: i64 = 100;
    let mut lat_offset: i64 = 0;
    let mut lon_offset: i64 = 0;
    while let Some((field, wt)) = wire.next_field()? {
        match (field, wt) {
            (1, 2) => {
                // StringTable: repeated bytes s = 1.
                let mut table = Wire::new(wire.bytes()?);
                while let Some((sf, swt)) = table.next_field()? {
                    if (sf, swt) == (1, 2) {
                        let bytes = table.bytes()?;
                        strings.push(
                            String::from_utf8(bytes.to_vec()).map_err(|_| PbfError::InvalidUtf8)?,
                        );
                        if strings.len() > STRING_TABLE_MAX {
                            return Err(PbfError::RecordLimitExceeded);
                        }
                    } else {
                        table.skip(swt)?;
                    }
                }
            }
            (2, 2) => groups.push(wire.bytes()?),
            (17, 0) => granularity = wire.varint()? as i64,
            // Field 18 is date_granularity: consumed, not used.
            (18, 0) => {
                wire.varint()?;
            }
            (19, 0) => lat_offset = wire.zigzag()?,
            (20, 0) => lon_offset = wire.zigzag()?,
            _ => wire.skip(wt)?,
        }
    }
    for group_data in groups {
        let mut group = Wire::new(group_data);
        while let Some((field, wt)) = group.next_field()? {
            match (field, wt) {
                (2, 2) => parse_dense_nodes(
                    group.bytes()?,
                    &strings,
                    granularity,
                    lat_offset,
                    lon_offset,
                    records,
                )?,
                (3, 2) => parse_way(group.bytes()?, &strings, records)?,
                (4, 2) => parse_relation(group.bytes()?, &strings, records)?,
                _ => group.skip(wt)?,
            }
            if records.len() > PBF_RECORDS_MAX {
                return Err(PbfError::RecordLimitExceeded);
            }
        }
    }
    Ok(())
}

/// Decode a whole PBF file into records plus the header's
/// replication timestamp (§4.1 framing: repeated
/// `u32be header_len | BlobHeader | Blob` units).
pub fn parse_pbf(input: &[u8]) -> PbfResult<(Vec<PbfRecord>, Option<ReplicationTimestamp>)> {
    if input.len() > PBF_INPUT_BYTES_MAX {
        return Err(PbfError::InputTooLarge);
    }
    let mut records = Vec::new();
    let mut timestamp = None;
    let mut pos = 0usize;
    while pos < input.len() {
        if pos + 4 > input.len() {
            return Err(PbfError::Truncated);
        }
        let header_len =
            u32::from_be_bytes([input[pos], input[pos + 1], input[pos + 2], input[pos + 3]])
                as usize;
        pos += 4;
        if header_len > 64 * 1024 {
            return Err(PbfError::BadBlobHeader);
        }
        let header_end = pos.checked_add(header_len).ok_or(PbfError::Truncated)?;
        if header_end > input.len() {
            return Err(PbfError::Truncated);
        }
        let (blob_type, data_size) = read_blob_header(&input[pos..header_end])?;
        pos = header_end;
        let blob_end = pos.checked_add(data_size).ok_or(PbfError::Truncated)?;
        if blob_end > input.len() {
            return Err(PbfError::Truncated);
        }
        let blob = read_blob(&input[pos..blob_end])?;
        pos = blob_end;
        match blob_type.as_str() {
            "OSMHeader" => {
                timestamp = parse_header_block(&blob, &mut records)?;
            }
            "OSMData" => parse_primitive_block(&blob, &mut records)?,
            _ => return Err(PbfError::BadBlobHeader),
        }
        if records.len() > PBF_RECORDS_MAX {
            return Err(PbfError::RecordLimitExceeded);
        }
    }
    Ok((records, timestamp))
}
