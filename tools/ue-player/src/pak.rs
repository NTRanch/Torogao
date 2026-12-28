//! Legacy pak container reader (G-T17 stage two).
//!
//! Layouts follow fathom's `unreal.rs`, the format spec of
//! record (read firsthand for this lane), plus the version 8
//! footer derived and proven by the G-T17 census
//! (GT17-CENSUS.md §V8): a 221-byte footer byte-identical in
//! shape to the v11 form, differing only in the version field
//! and in carrying a legacy index.
//!
//! Footer forms: v11/v12 and v8 in the 204-byte window (with
//! the 17-byte encryption-key GUID + flag prefix ahead of the
//! magic), v9 in the 222-byte form (extra byte at magic+44,
//! method slots at magic+45), and v5 in the 45-byte form. The
//! v5 form is taken because the shared legacy machinery makes
//! it genuinely free: same legacy index records in the v5
//! record order, the legacy method table (1 = Zlib), and a
//! 45-byte footer parse beside the others (fathom proves the
//! form on fifteen corpus paks). Any other version refuses
//! by name.
//!
//! Index forms: legacy (v5/v8/v9 — full per-entry records,
//! exact consumption, index SHA-1 verified against the
//! footer) and encoded path-hash (v11/v12 — encoded entries
//! decoded per fathom's `decode_entry`, paths from the full
//! directory index; the path-hash index is hash-verified and
//! recorded, never decoded; an index without an FDI refuses
//! by name, fathom's posture). An encrypted-index flag
//! refuses as `container_encrypted` — keys are never hunted.
//!
//! Entry extraction cross-checks the data-area header
//! against the index (the legacy header is the index
//! record's twin and must repeat it exactly; the encoded
//! header's sizes and method must agree), verifies the
//! stored span's SHA-1 against the header, then decodes
//! stored + Zlib (the in-crate inflate) and Oodle through
//! the same external-ooz discipline as `iostore.rs`.
//! Encrypted-bit entries refuse by name at extraction; Gzip,
//! LZ4 and any other named method refuse as
//! `unsupported_compression`.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::err::{Result, UeError};
use crate::sha1::Sha1;

pub const PAK_MAGIC: [u8; 4] = [0xe1, 0x12, 0x6f, 0x5a];
/// Fathom's PAK_ENTRIES_MAX.
pub const MAX_PAK_ENTRIES: u64 = 300_000;
/// Fathom's HEADER_BLOCKS_MAX.
pub const MAX_PAK_BLOCKS: i64 = 1_000_000;
/// Fathom's PAK_TARGET_BYTES_MAX (64 GiB).
pub const MAX_PAK_BYTES: u64 = 68_719_476_736;
const MAX_FSTRING_BYTES: u64 = 64 * 1024 * 1024;

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h = Sha1::new();
    h.update(data);
    h.finalize()
}

fn malformed(msg: impl Into<String>) -> UeError {
    UeError::PakMalformed(msg.into())
}

/// The legacy record tail order. The version 9 writer stores
/// the block size (shifted left by 8) before the encrypted
/// flag; versions 5 and 8 store the flag first and the block
/// size plainly. The v8 order is specimen-unproven (the one
/// v8 specimen's tail bytes are all zero, so both orders
/// close — GT17-CENSUS.md §V8); the v5 order is implemented
/// first for v8, as the census directs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecordOrder {
    FlagThenSize,
    SizeShiftedThenFlag,
}

impl RecordOrder {
    fn effective_block_size(&self, raw: u64) -> u64 {
        match self {
            RecordOrder::SizeShiftedThenFlag => raw >> 8,
            RecordOrder::FlagThenSize => raw,
        }
    }
}

/// Bounds-checked cursor over an index region, in fathom's
/// `RegionCursor` shape.
struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
    region: &'static str,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8], region: &'static str) -> Self {
        Cursor {
            bytes,
            pos: 0,
            region,
        }
    }

    fn read_bytes(&mut self, count: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(count)
            .filter(|end| *end <= self.bytes.len())
            .ok_or_else(|| {
                malformed(format!(
                    "pak {} ends mid-structure at byte {}",
                    self.region, self.pos
                ))
            })?;
        let slice = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn read_u8(&mut self) -> Result<u8> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(
            self.read_bytes(4)?.try_into().expect("4 bytes"),
        ))
    }

    fn read_u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(
            self.read_bytes(4)?.try_into().expect("4 bytes"),
        ))
    }

    fn read_i64(&mut self) -> Result<i64> {
        Ok(i64::from_le_bytes(
            self.read_bytes(8)?.try_into().expect("8 bytes"),
        ))
    }

    fn read_u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(
            self.read_bytes(8)?.try_into().expect("8 bytes"),
        ))
    }

    /// An Unreal `FString`: i32 length; positive counts UTF-8
    /// bytes including a terminating NUL, negative counts
    /// UTF-16LE code units including the NUL (fathom's rule).
    fn read_fstring(&mut self) -> Result<String> {
        let length = self.read_i32()?;
        if length == 0 {
            return Ok(String::new());
        }
        if length > 0 {
            if length as u64 > MAX_FSTRING_BYTES {
                return Err(malformed("pak FString length over cap"));
            }
            let bytes = self.read_bytes(length as usize)?;
            let text = std::str::from_utf8(bytes)
                .map_err(|_| malformed("pak FString is not valid UTF-8"))?;
            return Ok(text.strip_suffix('\0').unwrap_or(text).to_string());
        }
        let units = length.unsigned_abs() as u64;
        if units * 2 > MAX_FSTRING_BYTES {
            return Err(malformed("pak FString length overflows"));
        }
        let bytes = self.read_bytes((units * 2) as usize)?;
        let code_units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect();
        let text = String::from_utf16(&code_units)
            .map_err(|_| malformed("pak FString is not valid UTF-16"))?;
        Ok(text.strip_suffix('\0').unwrap_or(&text).to_string())
    }
}

/// The parsed pak footer.
#[derive(Debug)]
pub struct Footer {
    pub version: u32,
    pub index_offset: u64,
    pub index_size: u64,
    pub index_sha1: [u8; 20],
    pub encrypted_flag: bool,
    /// The five compression-method name slots (indices 1–5);
    /// empty for the 45-byte v5 form, which carries none.
    pub method_slots: Vec<String>,
    /// Total footer bytes including the GUID+flag prefix.
    pub footer_bytes: usize,
    /// True for the 45-byte v5 form (legacy method table).
    pub footer45: bool,
}

fn slot_names(raw: &[u8]) -> Vec<String> {
    let mut slots = Vec::with_capacity(5);
    for slot in 0..5 {
        let bytes = &raw[slot * 32..(slot + 1) * 32];
        let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
        slots.push(String::from_utf8_lossy(&bytes[..end]).into_owned());
    }
    slots
}

fn footer_fields(fixed: &[u8]) -> Result<(u64, u64, [u8; 20])> {
    let index_offset = i64::from_le_bytes(fixed[8..16].try_into().expect("8 bytes"));
    let index_size = i64::from_le_bytes(fixed[16..24].try_into().expect("8 bytes"));
    if index_offset < 0 || index_size < 0 {
        return Err(malformed(
            "pak footer declares a negative index offset/size",
        ));
    }
    let mut index_sha1 = [0u8; 20];
    index_sha1.copy_from_slice(&fixed[24..44]);
    Ok((index_offset as u64, index_size as u64, index_sha1))
}

/// Parse the footer in any supported layout, following
/// fathom's dispatch order: the 204-byte window first, then
/// the 222-byte v9 form (magic exactly 205 bytes before
/// EOF), then the 45-byte v5 form.
fn parse_footer(file: &mut File, len: u64) -> Result<Footer> {
    if len < 45 {
        return Err(UeError::PakTooSmall);
    }
    if len >= 204 {
        let tail = read_range(file, len - 204, 204)?;
        if tail[..4] == PAK_MAGIC {
            let version = u32::from_le_bytes(tail[4..8].try_into().expect("4 bytes"));
            match version {
                11 | 12 | 8 => {
                    let (index_offset, index_size, index_sha1) = footer_fields(&tail)?;
                    // The 17-byte GUID + flag prefix ahead of
                    // the magic (the census form for all three
                    // versions; v8's total is 221 bytes).
                    let (flag, total) = if len >= 221 {
                        let pre = read_range(file, len - 221, 17)?;
                        (pre[16] != 0, 221usize)
                    } else {
                        (false, 204usize)
                    };
                    return Ok(Footer {
                        version,
                        index_offset,
                        index_size,
                        index_sha1,
                        encrypted_flag: flag,
                        method_slots: slot_names(&tail[44..204]),
                        footer_bytes: total,
                        footer45: false,
                    });
                }
                v => return Err(UeError::UnsupportedPakVersion(v)),
            }
        }
    }
    if len >= 222 {
        let window = read_range(file, len - 222, 222)?;
        if window[17..21] == PAK_MAGIC {
            let version = u32::from_le_bytes(window[21..25].try_into().expect("4 bytes"));
            if version != 9 {
                return Err(UeError::UnsupportedPakVersion(version));
            }
            let (index_offset, index_size, index_sha1) = footer_fields(&window[17..])?;
            return Ok(Footer {
                version,
                index_offset,
                index_size,
                index_sha1,
                encrypted_flag: window[16] != 0,
                method_slots: slot_names(&window[17 + 45..17 + 45 + 160]),
                footer_bytes: 222,
                footer45: false,
            });
        }
    }
    let tail = read_range(file, len - 45, 45)?;
    if tail[1..5] == PAK_MAGIC {
        let version = u32::from_le_bytes(tail[5..9].try_into().expect("4 bytes"));
        if version != 5 {
            return Err(UeError::UnsupportedPakVersion(version));
        }
        let index_offset = i64::from_le_bytes(tail[9..17].try_into().expect("8 bytes"));
        let index_size = i64::from_le_bytes(tail[17..25].try_into().expect("8 bytes"));
        if index_offset < 0 || index_size < 0 {
            return Err(malformed(
                "pak footer declares a negative index offset/size",
            ));
        }
        let mut index_sha1 = [0u8; 20];
        index_sha1.copy_from_slice(&tail[25..45]);
        return Ok(Footer {
            version,
            index_offset: index_offset as u64,
            index_size: index_size as u64,
            index_sha1,
            encrypted_flag: tail[0] != 0,
            method_slots: Vec::new(),
            footer_bytes: 45,
            footer45: true,
        });
    }
    Err(UeError::BadPakMagic)
}

fn read_range(file: &mut File, offset: u64, count: u64) -> Result<Vec<u8>> {
    let mut buf = vec![0u8; count as usize];
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(&mut buf)?;
    Ok(buf)
}

/// The index-side facts of one legacy entry, which the
/// data-area header must repeat exactly (fathom's
/// `LegacyIndexFacts`).
#[derive(Debug, Clone)]
struct LegacyFacts {
    sha1: [u8; 20],
    /// (start, end) stored spans, relative to the entry
    /// offset.
    blocks: Vec<(u64, u64)>,
    /// Effective (unshifted) block size.
    block_size: u64,
    encrypted: bool,
    order: RecordOrder,
}

/// One pak entry, from either index form.
#[derive(Debug, Clone)]
pub struct PakEntry {
    pub path: String,
    pub offset: u64,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub method_index: u32,
    /// The index-side encrypted bit (the encoded bitfield's
    /// bit 22, or the legacy record's flag). The data-area
    /// header is cross-checked at extraction, but an entry
    /// whose index carries the bit refuses regardless.
    pub encrypted_bit: bool,
    /// Per-block stored sizes; empty when the form stores
    /// none (single unencrypted block: the compressed size
    /// is the one block).
    pub block_sizes: Vec<u64>,
    pub block_size: Option<u64>,
    /// The decode itself was inconsistent (block sizes do
    /// not sum to the compressed size).
    pub inconsistent: bool,
    pub deleted: bool,
    legacy: Option<LegacyFacts>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexForm {
    Legacy,
    Encoded,
}

impl IndexForm {
    pub fn label(&self) -> &'static str {
        match self {
            IndexForm::Legacy => "legacy",
            IndexForm::Encoded => "path-hash",
        }
    }
}

/// An opened pak: footer + verified, parsed index. Entry
/// payloads are read on demand.
pub struct Pak {
    pub path: PathBuf,
    pub len: u64,
    pub footer: Footer,
    pub mount: String,
    pub form: IndexForm,
    pub path_hash_seed: u64,
    pub phi: Option<(u64, u64)>,
    pub fdi: Option<(u64, u64)>,
    pub entries: Vec<PakEntry>,
    file: File,
}

struct AuxIndex {
    offset: u64,
    size: u64,
    sha1: [u8; 20],
}

fn read_aux(cursor: &mut Cursor) -> Result<Option<AuxIndex>> {
    let present = cursor.read_u32()?;
    if present == 0 {
        return Ok(None);
    }
    let offset = cursor.read_i64()?;
    let size = cursor.read_i64()?;
    if offset < 0 || size < 0 {
        return Err(malformed(
            "pak index declares a negative aux-index offset/size",
        ));
    }
    let mut sha1 = [0u8; 20];
    sha1.copy_from_slice(cursor.read_bytes(20)?);
    Ok(Some(AuxIndex {
        offset: offset as u64,
        size: size as u64,
        sha1,
    }))
}

fn read_legacy_entry(cursor: &mut Cursor, path: String, order: RecordOrder) -> Result<PakEntry> {
    let offset = cursor.read_i64()?;
    let compressed_size = cursor.read_i64()?;
    let uncompressed_size = cursor.read_i64()?;
    if offset < 0 || compressed_size < 0 || uncompressed_size < 0 {
        return Err(malformed(
            "pak legacy entry declares a negative offset or size",
        ));
    }
    let method_index_raw = cursor.read_i32()?;
    if method_index_raw < 0 {
        return Err(malformed(
            "pak legacy entry declares a negative method index",
        ));
    }
    let method_index = method_index_raw as u32;
    let mut sha1 = [0u8; 20];
    sha1.copy_from_slice(cursor.read_bytes(20)?);
    let mut blocks = Vec::new();
    if method_index != 0 {
        let count = cursor.read_i32()?;
        if !(0..=MAX_PAK_BLOCKS).contains(&(count as i64)) {
            return Err(malformed(format!(
                "pak legacy entry declares an implausible block count {count}"
            )));
        }
        for _ in 0..count {
            let start = cursor.read_i64()?;
            let end = cursor.read_i64()?;
            if start < 0 || end < start {
                return Err(malformed(
                    "pak legacy entry declares a negative or inverted block span",
                ));
            }
            blocks.push((start as u64, end as u64));
        }
    }
    let (encrypted, block_size_raw) = match order {
        RecordOrder::SizeShiftedThenFlag => {
            let raw = cursor.read_u32()?;
            (cursor.read_u8()? != 0, u64::from(raw))
        }
        RecordOrder::FlagThenSize => {
            let flag = cursor.read_u8()?;
            (flag != 0, u64::from(cursor.read_u32()?))
        }
    };
    let block_sizes: Vec<u64> = blocks.iter().map(|(s, e)| e - s).collect();
    let sum: u64 = block_sizes.iter().sum();
    Ok(PakEntry {
        path,
        offset: offset as u64,
        compressed_size: compressed_size as u64,
        uncompressed_size: uncompressed_size as u64,
        method_index,
        encrypted_bit: encrypted,
        block_sizes,
        block_size: if method_index == 0 {
            None
        } else {
            Some(order.effective_block_size(block_size_raw))
        },
        inconsistent: method_index != 0 && sum != compressed_size as u64,
        deleted: false,
        legacy: Some(LegacyFacts {
            sha1,
            blocks,
            block_size: order.effective_block_size(block_size_raw),
            encrypted,
            order,
        }),
    })
}

fn parse_index_legacy(bytes: &[u8], order: RecordOrder) -> Result<(String, Vec<PakEntry>)> {
    let mut cursor = Cursor::new(bytes, "index");
    let mount = cursor.read_fstring()?;
    let count_raw = cursor.read_i32()?;
    if count_raw < 0 {
        return Err(malformed("pak index declares a negative file count"));
    }
    if count_raw as u64 > MAX_PAK_ENTRIES {
        return Err(UeError::CountOverCap {
            what: "pak entry",
            count: count_raw as u64,
            cap: MAX_PAK_ENTRIES,
        });
    }
    let mut entries = Vec::with_capacity(count_raw as usize);
    for _ in 0..count_raw {
        let path = cursor.read_fstring()?;
        entries.push(read_legacy_entry(&mut cursor, path, order)?);
    }
    if cursor.pos != bytes.len() {
        return Err(malformed(format!(
            "pak index parse ends at byte {} of {} declared — the hash-verified region is structurally lying",
            cursor.pos,
            bytes.len()
        )));
    }
    Ok((mount, entries))
}

/// Bounds-checked cursor over one encoded-entry segment
/// (fathom's `SegmentCursor`).
struct SegmentCursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> SegmentCursor<'a> {
    fn read_u32(&mut self) -> Result<u32> {
        let end = self
            .pos
            .checked_add(4)
            .filter(|end| *end <= self.bytes.len())
            .ok_or_else(|| UeError::Truncated {
                section: "encoded pak entry",
                needed: self.pos + 4,
                have: self.bytes.len(),
            })?;
        let value = u32::from_le_bytes(self.bytes[self.pos..end].try_into().expect("4 bytes"));
        self.pos = end;
        Ok(value)
    }

    fn read_wide(&mut self, wide: bool) -> Result<u64> {
        if wide {
            let end = self
                .pos
                .checked_add(8)
                .filter(|end| *end <= self.bytes.len())
                .ok_or_else(|| UeError::Truncated {
                    section: "encoded pak entry",
                    needed: self.pos + 8,
                    have: self.bytes.len(),
                })?;
            let value = u64::from_le_bytes(self.bytes[self.pos..end].try_into().expect("8 bytes"));
            self.pos = end;
            Ok(value)
        } else {
            Ok(u64::from(self.read_u32()?))
        }
    }
}

/// Decode one encoded entry segment, in fathom's
/// `decode_entry` shape: the u32 bitfield (bits 0–5
/// block-size code, 6–21 block count, 22 encrypted, 23–28
/// method index, 29/30/31 the compressed/uncompressed/
/// offset u32-fit flags), the 0x3F block-size escape, the
/// 20-byte single-block layout P, and the standard layout N.
fn decode_entry(segment: &[u8], path: String) -> Result<PakEntry> {
    let mut cursor = SegmentCursor {
        bytes: segment,
        pos: 0,
    };
    let bitfield = cursor.read_u32()?;
    let method_index = (bitfield >> 23) & 0x3F;
    let blocks = u64::from((bitfield >> 6) & 0xFFFF);
    let encrypted = bitfield & (1 << 22) != 0;
    let block_size_code = bitfield & 0x3F;
    let escaped = if block_size_code == 0x3F {
        Some(u64::from(cursor.read_u32()?))
    } else {
        None
    };
    let coded_block_size = escaped.unwrap_or(u64::from(block_size_code) << 11);
    if method_index != 0 && block_size_code == 63 && blocks == 1 && segment.len() == 20 {
        // Layout P — single-block escaped.
        let offset = u64::from(cursor.read_u32()?);
        let uncompressed_size = u64::from(cursor.read_u32()?);
        let compressed_size = u64::from(cursor.read_u32()?);
        return Ok(PakEntry {
            path,
            offset,
            compressed_size,
            uncompressed_size,
            method_index,
            encrypted_bit: encrypted,
            block_sizes: vec![compressed_size],
            block_size: Some(coded_block_size),
            inconsistent: coded_block_size != uncompressed_size,
            deleted: false,
            legacy: None,
        });
    }
    // Layout N — standard.
    let offset = cursor.read_wide(bitfield & (1 << 31) == 0)?;
    let uncompressed_size = cursor.read_wide(bitfield & (1 << 30) == 0)?;
    let compressed_size = if method_index != 0 {
        cursor.read_wide(bitfield & (1 << 29) == 0)?
    } else {
        uncompressed_size
    };
    let (block_size, block_sizes, inconsistent) = if method_index == 0 {
        (None, Vec::new(), false)
    } else if blocks > 1 || encrypted {
        if blocks > MAX_PAK_BLOCKS as u64 {
            return Err(malformed(format!(
                "encoded pak entry declares an implausible block count {blocks}"
            )));
        }
        let mut sizes = Vec::with_capacity(blocks as usize);
        for _ in 0..blocks {
            sizes.push(u64::from(cursor.read_u32()?));
        }
        let stored_sum: u64 = if encrypted {
            sizes.iter().map(|s| encrypted_span(*s)).sum()
        } else {
            sizes.iter().sum()
        };
        (Some(coded_block_size), sizes, stored_sum != compressed_size)
    } else {
        (Some(coded_block_size), Vec::new(), false)
    };
    Ok(PakEntry {
        path,
        offset,
        compressed_size,
        uncompressed_size,
        method_index,
        encrypted_bit: encrypted,
        block_sizes,
        block_size,
        inconsistent,
        deleted: false,
        legacy: None,
    })
}

/// An encrypted entry's stored span for one block: the
/// plaintext block size rounded up to the AES block.
fn encrypted_span(stored_len: u64) -> u64 {
    stored_len.div_ceil(16) * 16
}

/// Parse the full directory index: directory count, per
/// directory an FString name + file count, per file an
/// FString name + i32 encoded-blob offset (`i32::MIN` is
/// UE's deleted-entry marker). The carried total must
/// equal the index's declared file count (fathom's rule).
fn parse_fdi(bytes: &[u8], file_count: u32, blob_len: usize) -> Result<Vec<(String, u32)>> {
    let mut cursor = Cursor::new(bytes, "full directory index");
    let directory_count_raw = cursor.read_i32()?;
    if directory_count_raw < 0 || directory_count_raw as u64 > MAX_PAK_ENTRIES {
        return Err(malformed("pak FDI declares an implausible directory count"));
    }
    let mut files: Vec<(String, u32)> = Vec::new();
    for _ in 0..directory_count_raw {
        let directory = cursor.read_fstring()?;
        let count_raw = cursor.read_i32()?;
        if count_raw < 0 {
            return Err(malformed("pak FDI declares a negative file count"));
        }
        for _ in 0..count_raw {
            let name = cursor.read_fstring()?;
            let offset = cursor.read_i32()?;
            if offset == i32::MIN {
                files.push((format!("{directory}{name}"), u32::MAX));
                continue;
            }
            if offset < 0 || offset as usize >= blob_len.max(1) {
                return Err(UeError::Truncated {
                    section: "pak FDI file offset",
                    needed: offset as usize,
                    have: blob_len,
                });
            }
            files.push((format!("{directory}{name}"), offset as u32));
        }
    }
    if files.len() as u64 != u64::from(file_count) {
        return Err(malformed(format!(
            "pak FDI carries {} files but the index declares {}",
            files.len(),
            file_count
        )));
    }
    Ok(files)
}

impl Pak {
    pub fn open(path: &Path) -> Result<Pak> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        if len > MAX_PAK_BYTES {
            return Err(UeError::CountOverCap {
                what: "pak bytes",
                count: len,
                cap: MAX_PAK_BYTES,
            });
        }
        let footer = parse_footer(&mut file, len)?;
        if footer.encrypted_flag {
            return Err(UeError::ContainerEncrypted);
        }
        if footer.index_offset + footer.index_size > len {
            return Err(UeError::Truncated {
                section: "pak index",
                needed: (footer.index_offset + footer.index_size) as usize,
                have: len as usize,
            });
        }
        let index_bytes = read_range(&mut file, footer.index_offset, footer.index_size)?;
        if sha1(&index_bytes) != footer.index_sha1 {
            return Err(UeError::PakIndexHashMismatch);
        }
        let order = match footer.version {
            9 => RecordOrder::SizeShiftedThenFlag,
            _ => RecordOrder::FlagThenSize,
        };
        let (mount, form, seed, phi, fdi, entries) = match footer.version {
            11 | 12 => {
                let (mount, seed, phi_aux, fdi_aux, blob) = parse_index_encoded(&index_bytes)?;
                // The path-hash index is hash-verified and
                // recorded, never decoded (fathom's posture).
                let phi = match &phi_aux {
                    Some(aux) => {
                        let region = read_range(&mut file, aux.offset, aux.size)?;
                        if sha1(&region) != aux.sha1 {
                            return Err(UeError::PakAuxHashMismatch("path-hash index"));
                        }
                        Some((aux.offset, aux.size))
                    }
                    None => None,
                };
                let Some(fdi_aux) = fdi_aux else {
                    return Err(UeError::PakNoDirectoryIndex);
                };
                let fdi_bytes = read_range(&mut file, fdi_aux.offset, fdi_aux.size)?;
                if sha1(&fdi_bytes) != fdi_aux.sha1 {
                    return Err(UeError::PakAuxHashMismatch("full directory index"));
                }
                let files = parse_fdi(&fdi_bytes, count_of(&index_bytes)?, blob.len())?;
                // Segment boundaries: the sorted distinct FDI
                // offsets (fathom's rule).
                let mut boundaries: Vec<u32> = files
                    .iter()
                    .map(|(_, o)| *o)
                    .filter(|o| *o != u32::MAX)
                    .collect();
                boundaries.sort_unstable();
                boundaries.dedup();
                let mut entries = Vec::with_capacity(files.len());
                for (path, blob_offset) in &files {
                    if *blob_offset == u32::MAX {
                        entries.push(PakEntry {
                            path: path.clone(),
                            offset: 0,
                            compressed_size: 0,
                            uncompressed_size: 0,
                            method_index: 0,
                            encrypted_bit: false,
                            block_sizes: Vec::new(),
                            block_size: None,
                            inconsistent: false,
                            deleted: true,
                            legacy: None,
                        });
                        continue;
                    }
                    let start = *blob_offset as usize;
                    let next = boundaries
                        .iter()
                        .copied()
                        .find(|b| *b > *blob_offset)
                        .map(|b| b as usize)
                        .unwrap_or(blob.len());
                    entries.push(decode_entry(&blob[start..next], path.clone())?);
                }
                (
                    mount,
                    IndexForm::Encoded,
                    seed,
                    phi,
                    Some((fdi_aux.offset, fdi_aux.size)),
                    entries,
                )
            }
            _ => {
                let (mount, entries) = parse_index_legacy(&index_bytes, order)?;
                (mount, IndexForm::Legacy, 0, None, None, entries)
            }
        };
        Ok(Pak {
            path: path.to_path_buf(),
            len,
            footer,
            mount,
            form,
            path_hash_seed: seed,
            phi,
            fdi,
            entries,
            file,
        })
    }

    /// The recorded name of one compression-method index.
    /// Index 0 is always `None`; the 45-byte v5 form resolves
    /// through the legacy table (1 = Zlib only); the other
    /// forms resolve through the footer's name slots, and an
    /// empty slot is unnamed (fathom's rule).
    pub fn method_name(&self, method_index: u32) -> Option<String> {
        if method_index == 0 {
            return Some("None".to_string());
        }
        if self.footer.footer45 {
            return match method_index {
                1 => Some("Zlib".to_string()),
                _ => None,
            };
        }
        let name = self.footer.method_slots.get((method_index - 1) as usize)?;
        if name.is_empty() {
            None
        } else {
            Some(name.clone())
        }
    }

    fn read_at(&mut self, offset: u64, count: u64) -> Result<Vec<u8>> {
        if offset + count > self.len {
            return Err(UeError::Truncated {
                section: "pak entry",
                needed: (offset + count) as usize,
                have: self.len as usize,
            });
        }
        read_range(&mut self.file, offset, count)
    }

    /// Extract and verify one entry's payload: data-area
    /// header cross-check, stored-span SHA-1, then decode.
    pub fn extract(&mut self, index: usize, ooz: Option<&Path>) -> Result<Vec<u8>> {
        let entry = self
            .entries
            .get(index)
            .ok_or_else(|| malformed(format!("entry index {index} out of range")))?
            .clone();
        if entry.deleted {
            return Err(malformed(format!(
                "entry {} is a deleted marker",
                entry.path
            )));
        }
        if entry.inconsistent {
            return Err(malformed(format!(
                "index_inconsistent entry {} (block sizes do not sum to the compressed size)",
                entry.path
            )));
        }
        let method_name = self.method_name(entry.method_index).ok_or_else(|| {
            malformed(format!(
                "index_inconsistent entry {} (method index {} names an unnamed footer slot)",
                entry.path, entry.method_index
            ))
        })?;
        let header = match &entry.legacy {
            Some(facts) => self.read_legacy_header(&entry, facts)?,
            None => {
                let header = self.read_data_header(&entry)?;
                if (header.offset != 0 && header.offset != entry.offset)
                    || header.compressed_size != entry.compressed_size
                    || header.uncompressed_size != entry.uncompressed_size
                    || header.method_index != entry.method_index
                {
                    return Err(UeError::PakHeaderMismatch(entry.path.clone()));
                }
                header
            }
        };
        if header.encrypted || entry.encrypted_bit {
            return Err(UeError::PakEntryEncrypted(entry.path.clone()));
        }
        let data_start = entry.offset + header.header_size;
        let stored = self.read_at(data_start, entry.compressed_size)?;
        if sha1(&stored) != header.sha1 {
            return Err(UeError::PakEntryHashMismatch(entry.path.clone()));
        }
        let payload = decode_payload(&entry, &stored, &method_name, ooz)?;
        if payload.len() as u64 != entry.uncompressed_size {
            return Err(malformed(format!(
                "entry {} payload is {} bytes against a declared {}",
                entry.path,
                payload.len(),
                entry.uncompressed_size
            )));
        }
        Ok(payload)
    }

    /// The encoded path's data-area header (fathom's
    /// `parse_data_header`): 48-byte fixed head, then for a
    /// compressed entry an i32 block count + 16 bytes per
    /// block + flag byte + 4 tail bytes (header size 53 for
    /// method 0, 57 + 16·n otherwise).
    fn read_data_header(&mut self, entry: &PakEntry) -> Result<DataHeader> {
        let head = self.read_at(entry.offset, 48)?;
        let offset = i64::from_le_bytes(head[0..8].try_into().expect("8 bytes"));
        let compressed_size = i64::from_le_bytes(head[8..16].try_into().expect("8 bytes"));
        let uncompressed_size = i64::from_le_bytes(head[16..24].try_into().expect("8 bytes"));
        let method_index = u32::from_le_bytes(head[24..28].try_into().expect("4 bytes"));
        let mut sha1 = [0u8; 20];
        sha1.copy_from_slice(&head[28..48]);
        if offset < 0 || compressed_size < 0 || uncompressed_size < 0 {
            return Err(malformed("pak data-area header declares negative sizes"));
        }
        let (header_size, encrypted) = if method_index != 0 {
            let count_bytes = self.read_at(entry.offset + 48, 4)?;
            let block_count = i32::from_le_bytes(count_bytes.try_into().expect("4 bytes"));
            if !(0..=MAX_PAK_BLOCKS).contains(&(block_count as i64)) {
                return Err(malformed(format!(
                    "pak data-area header declares an implausible block count {block_count}"
                )));
            }
            let tail_at = entry.offset + 52 + 16 * block_count as u64;
            let tail = self.read_at(tail_at, 1)?;
            (tail_at - entry.offset + 1 + 4, tail[0] != 0)
        } else {
            let tail = self.read_at(entry.offset + 48, 1)?;
            (53, tail[0] != 0)
        };
        Ok(DataHeader {
            offset: offset as u64,
            compressed_size: compressed_size as u64,
            uncompressed_size: uncompressed_size as u64,
            method_index,
            sha1,
            header_size,
            encrypted,
        })
    }

    /// The legacy data-area header: the index record's twin.
    /// It must repeat the index record exactly (SHA-1, block
    /// table, block size, encryption flag), and its block
    /// spans must tile the stored span from the header size
    /// (fathom's `parse_legacy_header`).
    fn read_legacy_header(&mut self, entry: &PakEntry, facts: &LegacyFacts) -> Result<DataHeader> {
        let head = self.read_at(entry.offset, 48)?;
        let offset = i64::from_le_bytes(head[0..8].try_into().expect("8 bytes"));
        let compressed_size = i64::from_le_bytes(head[8..16].try_into().expect("8 bytes"));
        let uncompressed_size = i64::from_le_bytes(head[16..24].try_into().expect("8 bytes"));
        let method_index = u32::from_le_bytes(head[24..28].try_into().expect("4 bytes"));
        let mut sha1 = [0u8; 20];
        sha1.copy_from_slice(&head[28..48]);
        if offset < 0 || compressed_size < 0 || uncompressed_size < 0 {
            return Err(malformed("pak data-area header declares negative sizes"));
        }
        let compressed_size = compressed_size as u64;
        let uncompressed_size = uncompressed_size as u64;
        let mut position = entry.offset + 48;
        let mut blocks: Vec<(u64, u64)> = Vec::new();
        if method_index != 0 {
            let count_bytes = self.read_at(position, 4)?;
            let block_count = i32::from_le_bytes(count_bytes.try_into().expect("4 bytes"));
            if !(0..=MAX_PAK_BLOCKS).contains(&(block_count as i64)) {
                return Err(malformed(format!(
                    "pak data-area header declares an implausible block count {block_count}"
                )));
            }
            position += 4;
            for _ in 0..block_count {
                let pair = self.read_at(position, 16)?;
                let start = i64::from_le_bytes(pair[0..8].try_into().expect("8 bytes"));
                let end = i64::from_le_bytes(pair[8..16].try_into().expect("8 bytes"));
                if start < 0 || end < start {
                    return Err(malformed(
                        "pak data-area header declares a negative or inverted block span",
                    ));
                }
                blocks.push((start as u64, end as u64));
                position += 16;
            }
        }
        let tail = self.read_at(position, 5)?;
        let (encrypted, block_size) = match facts.order {
            RecordOrder::SizeShiftedThenFlag => (
                tail[4] != 0,
                u64::from(u32::from_le_bytes(tail[0..4].try_into().expect("4 bytes"))) >> 8,
            ),
            RecordOrder::FlagThenSize => (
                tail[0] != 0,
                u64::from(u32::from_le_bytes(tail[1..5].try_into().expect("4 bytes"))),
            ),
        };
        let header_size = position - entry.offset + 5;
        if sha1 != facts.sha1
            || blocks != facts.blocks
            || block_size != facts.block_size
            || encrypted != facts.encrypted
        {
            return Err(UeError::PakHeaderMismatch(entry.path.clone()));
        }
        let mut expected_start = header_size;
        for (start, end) in &blocks {
            if *start != expected_start {
                return Err(UeError::PakHeaderMismatch(entry.path.clone()));
            }
            expected_start = *end;
        }
        if !blocks.is_empty() && expected_start != header_size + compressed_size {
            return Err(UeError::PakHeaderMismatch(entry.path.clone()));
        }
        Ok(DataHeader {
            offset: offset as u64,
            compressed_size,
            uncompressed_size,
            method_index,
            sha1,
            header_size,
            encrypted,
        })
    }
}

struct DataHeader {
    offset: u64,
    compressed_size: u64,
    uncompressed_size: u64,
    method_index: u32,
    sha1: [u8; 20],
    header_size: u64,
    encrypted: bool,
}

/// The declared file count of an encoded index region
/// (mount + count are its first two fields).
fn count_of(index_bytes: &[u8]) -> Result<u32> {
    let mut cursor = Cursor::new(index_bytes, "index");
    let _mount = cursor.read_fstring()?;
    let count = cursor.read_i32()?;
    if count < 0 {
        return Err(malformed("pak index declares a negative file count"));
    }
    Ok(count as u32)
}

/// The encoded index's parsed pieces: mount point,
/// path-hash seed, the two aux indexes, and the
/// encoded-entries blob.
type EncodedIndex = (String, u64, Option<AuxIndex>, Option<AuxIndex>, Vec<u8>);

/// Parse the encoded (path-hash) index region under the
/// exact-consumption rule (fathom's `parse_index_impl`).
fn parse_index_encoded(bytes: &[u8]) -> Result<EncodedIndex> {
    let mut cursor = Cursor::new(bytes, "index");
    let mount = cursor.read_fstring()?;
    let count_raw = cursor.read_i32()?;
    if count_raw < 0 {
        return Err(malformed("pak index declares a negative file count"));
    }
    if count_raw as u64 > MAX_PAK_ENTRIES {
        return Err(UeError::CountOverCap {
            what: "pak entry",
            count: count_raw as u64,
            cap: MAX_PAK_ENTRIES,
        });
    }
    let seed = cursor.read_u64()?;
    let phi = read_aux(&mut cursor)?;
    let fdi = read_aux(&mut cursor)?;
    let blob_len = cursor.read_i32()?;
    if blob_len < 0 {
        return Err(malformed(
            "pak index declares a negative encoded-entries length",
        ));
    }
    let blob = cursor.read_bytes(blob_len as usize)?.to_vec();
    let _legacy_file_count = cursor.read_i32()?;
    if cursor.pos != bytes.len() {
        return Err(malformed(format!(
            "pak index parse ends at byte {} of {} declared — the hash-verified region is structurally lying",
            cursor.pos,
            bytes.len()
        )));
    }
    Ok((mount, seed, phi, fdi, blob))
}

/// Decode one entry's verified stored bytes by method.
/// Stored and Zlib decode in-crate; Oodle goes through the
/// external ooz discipline of `iostore.rs`; Gzip, LZ4 and
/// any other named method refuse by name.
fn decode_payload(
    entry: &PakEntry,
    stored: &[u8],
    method_name: &str,
    ooz: Option<&Path>,
) -> Result<Vec<u8>> {
    match method_name {
        "None" => {
            if entry.compressed_size != entry.uncompressed_size {
                return Err(malformed(format!(
                    "stored entry {} with differing compressed/uncompressed sizes",
                    entry.path
                )));
            }
            Ok(stored.to_vec())
        }
        "Zlib" | "Oodle" => {
            let sizes: Vec<u64> = if entry.block_sizes.is_empty() {
                vec![entry.compressed_size]
            } else {
                entry.block_sizes.clone()
            };
            let mut out = Vec::with_capacity(entry.uncompressed_size as usize);
            let mut at = 0usize;
            for size in &sizes {
                let size = *size as usize;
                let block = stored
                    .get(at..at + size)
                    .ok_or_else(|| malformed("entry block overruns the stored span"))?;
                let remaining = entry.uncompressed_size as usize - out.len();
                let expected = match entry.block_size {
                    Some(bs) if bs > 0 => (bs as usize).min(remaining),
                    _ => remaining,
                };
                let decoded = if method_name == "Zlib" {
                    crate::inflate::decompress_zlib(block, expected)?
                } else {
                    crate::iostore::decode_oodle(block, expected, ooz)?
                };
                out.extend_from_slice(&decoded);
                at += size;
            }
            Ok(out)
        }
        other => Err(UeError::UnsupportedCompression(other.to_string())),
    }
}

/// Find a title's paks: every .pak under the directory,
/// largest first (the game pak is the primary).
pub fn find_paks(title_dir: &Path) -> Result<Vec<PathBuf>> {
    let mut found: Vec<PathBuf> = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = vec![(title_dir.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        if depth > 12 {
            continue;
        }
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if path.is_dir() {
                stack.push((path, depth + 1));
            } else if name.to_lowercase().ends_with(".pak") {
                found.push(path);
            }
        }
    }
    if found.is_empty() {
        return Err(UeError::NoContainer(title_dir.display().to_string()));
    }
    found.sort_by_key(|p| {
        let len = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        std::cmp::Reverse(len)
    });
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fstring(out: &mut Vec<u8>, s: &str) {
        out.extend_from_slice(&((s.len() + 1) as i32).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
        out.push(0);
    }

    /// A zlib stream made of stored DEFLATE blocks: valid
    /// input for the in-crate inflate, no compressor needed.
    fn zlib_stored(data: &[u8]) -> Vec<u8> {
        let mut out = vec![0x78, 0x01];
        if data.is_empty() {
            out.extend_from_slice(&[1, 0, 0, 0xFF, 0xFF]);
        }
        for (i, chunk) in data.chunks(65535).enumerate() {
            let last = (i + 1) * 65535 >= data.len();
            out.push(if last { 1 } else { 0 });
            out.extend_from_slice(&(chunk.len() as u16).to_le_bytes());
            out.extend_from_slice(&(!(chunk.len() as u16)).to_le_bytes());
            out.extend_from_slice(chunk);
        }
        out.extend_from_slice(&crate::inflate::adler32(data).to_be_bytes());
        out
    }

    struct Spec {
        path: &'static str,
        payload: Vec<u8>,
        method: u32, // 0 = stored, 1 = first footer slot
    }

    fn spec(path: &'static str, payload: &[u8], method: u32) -> Spec {
        Spec {
            path,
            payload: payload.to_vec(),
            method,
        }
    }

    fn stored_bytes(s: &Spec) -> Vec<u8> {
        if s.method == 0 {
            s.payload.clone()
        } else {
            zlib_stored(&s.payload)
        }
    }

    /// One legacy record (index copy and data-area twin are
    /// the same bytes after the path, per the format).
    fn legacy_record(order: RecordOrder, offset: u64, s: &Spec, stored: &[u8]) -> (Vec<u8>, u64) {
        let header_size: u64 = if s.method == 0 { 53 } else { 57 + 16 };
        let mut rec = Vec::new();
        rec.extend_from_slice(&(offset as i64).to_le_bytes());
        rec.extend_from_slice(&(stored.len() as i64).to_le_bytes());
        rec.extend_from_slice(&(s.payload.len() as i64).to_le_bytes());
        rec.extend_from_slice(&(s.method as i32).to_le_bytes());
        rec.extend_from_slice(&sha1(stored));
        if s.method != 0 {
            rec.extend_from_slice(&1i32.to_le_bytes());
            rec.extend_from_slice(&(header_size as i64).to_le_bytes());
            rec.extend_from_slice(&((header_size + stored.len() as u64) as i64).to_le_bytes());
        }
        // Block size: single-block entries carry the payload
        // size (fathom's v9 finding); stored entries carry 0.
        let effective = if s.method == 0 {
            0u32
        } else {
            s.payload.len() as u32
        };
        match order {
            RecordOrder::SizeShiftedThenFlag => {
                rec.extend_from_slice(&(effective << 8).to_le_bytes());
                rec.push(0);
            }
            RecordOrder::FlagThenSize => {
                rec.push(0);
                rec.extend_from_slice(&effective.to_le_bytes());
            }
        }
        (rec, header_size)
    }

    /// Build a legacy pak: data area, legacy index, footer
    /// in the version's form (9 = 222-byte, 8 = 221-byte,
    /// 5 = 45-byte).
    fn build_legacy(version: u32, specs: &[Spec]) -> Vec<u8> {
        let order = if version == 9 {
            RecordOrder::SizeShiftedThenFlag
        } else {
            RecordOrder::FlagThenSize
        };
        let mut out: Vec<u8> = Vec::new();
        let mut records: Vec<Vec<u8>> = Vec::new();
        for s in specs {
            let stored = stored_bytes(s);
            let (rec, header_size) = legacy_record(order, out.len() as u64, s, &stored);
            assert_eq!(rec.len() as u64, header_size);
            out.extend_from_slice(&rec);
            out.extend_from_slice(&stored);
            records.push(rec);
        }
        let index_offset = out.len() as u64;
        let mut index: Vec<u8> = Vec::new();
        fstring(&mut index, "../../../");
        index.extend_from_slice(&(specs.len() as i32).to_le_bytes());
        for (s, rec) in specs.iter().zip(&records) {
            fstring(&mut index, s.path);
            index.extend_from_slice(rec);
        }
        let index_size = index.len() as u64;
        let index_sha1 = sha1(&index);
        out.extend_from_slice(&index);
        match version {
            9 => {
                out.extend_from_slice(&[0u8; 16]);
                out.push(0); // encrypted-index flag
                out.extend_from_slice(&PAK_MAGIC);
                out.extend_from_slice(&9u32.to_le_bytes());
                out.extend_from_slice(&(index_offset as i64).to_le_bytes());
                out.extend_from_slice(&(index_size as i64).to_le_bytes());
                out.extend_from_slice(&index_sha1);
                out.push(0); // the v9 extra byte at magic+44
                let mut slot = b"Zlib".to_vec();
                slot.resize(32, 0);
                out.extend_from_slice(&slot);
                out.extend_from_slice(&[0u8; 128]);
            }
            8 => {
                out.extend_from_slice(&[0u8; 16]);
                out.push(0);
                out.extend_from_slice(&PAK_MAGIC);
                out.extend_from_slice(&8u32.to_le_bytes());
                out.extend_from_slice(&(index_offset as i64).to_le_bytes());
                out.extend_from_slice(&(index_size as i64).to_le_bytes());
                out.extend_from_slice(&index_sha1);
                let mut slot = b"Zlib".to_vec();
                slot.resize(32, 0);
                out.extend_from_slice(&slot);
                out.extend_from_slice(&[0u8; 128]);
            }
            5 => {
                out.push(0); // encrypted-index flag
                out.extend_from_slice(&PAK_MAGIC);
                out.extend_from_slice(&5u32.to_le_bytes());
                out.extend_from_slice(&(index_offset as i64).to_le_bytes());
                out.extend_from_slice(&(index_size as i64).to_le_bytes());
                out.extend_from_slice(&index_sha1);
            }
            v => panic!("builder version {v}"),
        }
        out
    }

    struct EncodedOpts {
        with_phi: bool,
        with_fdi: bool,
        slots: [&'static str; 5],
        encrypted_entry: Option<usize>,
    }

    impl Default for EncodedOpts {
        fn default() -> Self {
            EncodedOpts {
                with_phi: true,
                with_fdi: true,
                slots: ["Zlib", "", "", "", ""],
                encrypted_entry: None,
            }
        }
    }

    /// Build an encoded (v11) pak: data area, PHI region,
    /// FDI region, encoded index, 221-byte footer.
    fn build_encoded(specs: &[Spec], opts: &EncodedOpts) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        let mut segments: Vec<Vec<u8>> = Vec::new();
        for (i, s) in specs.iter().enumerate() {
            let stored = stored_bytes(s);
            let offset = out.len() as u64;
            let header_size: u64 = if s.method == 0 { 53 } else { 73 };
            // Data-area header.
            let mut head = Vec::new();
            head.extend_from_slice(&(offset as i64).to_le_bytes());
            head.extend_from_slice(&(stored.len() as i64).to_le_bytes());
            head.extend_from_slice(&(s.payload.len() as i64).to_le_bytes());
            head.extend_from_slice(&(s.method as i32).to_le_bytes());
            head.extend_from_slice(&sha1(&stored));
            if s.method != 0 {
                head.extend_from_slice(&1i32.to_le_bytes());
                head.extend_from_slice(&(header_size as i64).to_le_bytes());
                head.extend_from_slice(&((header_size + stored.len() as u64) as i64).to_le_bytes());
            }
            head.push(0); // encrypted flag byte
            head.extend_from_slice(&[0u8; 4]); // tail
            assert_eq!(head.len() as u64, header_size);
            out.extend_from_slice(&head);
            out.extend_from_slice(&stored);
            // Encoded segment.
            let encrypted = opts.encrypted_entry == Some(i);
            let mut bitfield: u32 = 0;
            let mut seg: Vec<u8> = Vec::new();
            if s.method == 0 {
                bitfield |= 1 << 31; // offset fits u32
                bitfield |= 1 << 30; // uncompressed fits u32
                seg.extend_from_slice(&(offset as u32).to_le_bytes());
                seg.extend_from_slice(&(s.payload.len() as u32).to_le_bytes());
            } else {
                // Layout P shape: code 63 escape = uncompressed
                // size, one block, 20-byte segment.
                bitfield |= 63;
                bitfield |= 1 << 6; // one block
                bitfield |= (s.method & 0x3F) << 23;
                if encrypted {
                    bitfield |= 1 << 22;
                }
                seg.extend_from_slice(&(s.payload.len() as u32).to_le_bytes());
                seg.extend_from_slice(&(offset as u32).to_le_bytes());
                seg.extend_from_slice(&(s.payload.len() as u32).to_le_bytes());
                seg.extend_from_slice(&(stored.len() as u32).to_le_bytes());
            }
            let mut full = bitfield.to_le_bytes().to_vec();
            full.extend_from_slice(&seg);
            segments.push(full);
        }
        // PHI region (hash-verified, never decoded).
        let phi_offset = out.len() as u64;
        let phi_bytes: Vec<u8> = b"synthetic path-hash region".to_vec();
        out.extend_from_slice(&phi_bytes);
        // FDI region.
        let mut blob: Vec<u8> = Vec::new();
        let mut blob_offsets: Vec<u32> = Vec::new();
        for seg in &segments {
            blob_offsets.push(blob.len() as u32);
            blob.extend_from_slice(seg);
        }
        let mut dirs: Vec<(String, Vec<(String, u32)>)> = Vec::new();
        for (s, off) in specs.iter().zip(&blob_offsets) {
            let cut = s.path.rfind('/').map(|i| i + 1).unwrap_or(0);
            let (dir, name) = (&s.path[..cut], &s.path[cut..]);
            match dirs.iter_mut().find(|(d, _)| d == dir) {
                Some((_, files)) => files.push((name.to_string(), *off)),
                None => dirs.push((dir.to_string(), vec![(name.to_string(), *off)])),
            }
        }
        let mut fdi: Vec<u8> = Vec::new();
        fdi.extend_from_slice(&(dirs.len() as i32).to_le_bytes());
        for (dir, files) in &dirs {
            fstring(&mut fdi, dir);
            fdi.extend_from_slice(&(files.len() as i32).to_le_bytes());
            for (name, off) in files {
                fstring(&mut fdi, name);
                fdi.extend_from_slice(&(*off as i32).to_le_bytes());
            }
        }
        let fdi_offset = out.len() as u64;
        let fdi_sha1 = sha1(&fdi);
        out.extend_from_slice(&fdi);
        // Primary index.
        let index_offset = out.len() as u64;
        let mut index: Vec<u8> = Vec::new();
        fstring(&mut index, "../../../");
        index.extend_from_slice(&(specs.len() as i32).to_le_bytes());
        index.extend_from_slice(&12345u64.to_le_bytes()); // path-hash seed
        if opts.with_phi {
            index.extend_from_slice(&1u32.to_le_bytes());
            index.extend_from_slice(&(phi_offset as i64).to_le_bytes());
            index.extend_from_slice(&(phi_bytes.len() as i64).to_le_bytes());
            index.extend_from_slice(&sha1(&phi_bytes));
        } else {
            index.extend_from_slice(&0u32.to_le_bytes());
        }
        if opts.with_fdi {
            index.extend_from_slice(&1u32.to_le_bytes());
            index.extend_from_slice(&(fdi_offset as i64).to_le_bytes());
            index.extend_from_slice(&(fdi.len() as i64).to_le_bytes());
            index.extend_from_slice(&fdi_sha1);
        } else {
            index.extend_from_slice(&0u32.to_le_bytes());
        }
        index.extend_from_slice(&(blob.len() as i32).to_le_bytes());
        index.extend_from_slice(&blob);
        index.extend_from_slice(&0i32.to_le_bytes()); // legacy file count
        let index_size = index.len() as u64;
        let index_sha1 = sha1(&index);
        out.extend_from_slice(&index);
        // Footer (221-byte v11 form).
        out.extend_from_slice(&[0u8; 16]);
        out.push(0);
        out.extend_from_slice(&PAK_MAGIC);
        out.extend_from_slice(&11u32.to_le_bytes());
        out.extend_from_slice(&(index_offset as i64).to_le_bytes());
        out.extend_from_slice(&(index_size as i64).to_le_bytes());
        out.extend_from_slice(&index_sha1);
        for name in &opts.slots {
            let mut slot = name.as_bytes().to_vec();
            slot.resize(32, 0);
            out.extend_from_slice(&slot);
        }
        out
    }

    fn open_bytes(bytes: &[u8]) -> Result<Pak> {
        static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("ue-player-pak-test-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("test.pak");
        std::fs::write(&path, bytes).expect("write fixture");
        Pak::open(&path)
    }

    fn extract_all(bytes: &[u8]) -> Vec<Vec<u8>> {
        let mut pak = open_bytes(bytes).expect("open fixture");
        let mut out = Vec::new();
        for i in 0..pak.entries.len() {
            out.push(pak.extract(i, None).expect("extract entry"));
        }
        out
    }

    #[test]
    fn legacy_v9_stored_and_zlib() {
        let specs = [
            spec("Game/Content/a.txt", b"stored payload", 0),
            spec("Game/Content/b.bin", b"zlib payload zlib payload", 1),
        ];
        let bytes = build_legacy(9, &specs);
        let pak = open_bytes(&bytes).expect("v9 open");
        assert_eq!(pak.footer.version, 9);
        assert_eq!(pak.footer.footer_bytes, 222);
        assert_eq!(pak.entries.len(), 2);
        assert_eq!(pak.method_name(1).as_deref(), Some("Zlib"));
        let out = extract_all(&bytes);
        assert_eq!(out[0], b"stored payload");
        assert_eq!(out[1], b"zlib payload zlib payload");
    }

    #[test]
    fn legacy_v8_derived_footer() {
        let specs = [spec("Game/Content/only.txt", b"v8 stored", 0)];
        let bytes = build_legacy(8, &specs);
        let pak = open_bytes(&bytes).expect("v8 open");
        assert_eq!(pak.footer.version, 8);
        assert_eq!(pak.footer.footer_bytes, 221);
        assert_eq!(pak.entries.len(), 1);
        let out = extract_all(&bytes);
        assert_eq!(out[0], b"v8 stored");
    }

    #[test]
    fn legacy_v5_footer45() {
        let specs = [
            spec("Game/Content/a.txt", b"v5 stored", 0),
            spec("Game/Content/b.bin", b"v5 zlib v5 zlib", 1),
        ];
        let bytes = build_legacy(5, &specs);
        let pak = open_bytes(&bytes).expect("v5 open");
        assert_eq!(pak.footer.version, 5);
        assert_eq!(pak.footer.footer_bytes, 45);
        let out = extract_all(&bytes);
        assert_eq!(out[0], b"v5 stored");
        assert_eq!(out[1], b"v5 zlib v5 zlib");
    }

    #[test]
    fn encoded_v11_phi_fdi() {
        let specs = [
            spec("Game/Content/a.txt", b"encoded stored", 0),
            spec("Game/Content/Sub/b.bin", b"encoded zlib encoded zlib", 1),
        ];
        let bytes = build_encoded(&specs, &EncodedOpts::default());
        let pak = open_bytes(&bytes).expect("v11 open");
        assert_eq!(pak.footer.version, 11);
        assert_eq!(pak.form, IndexForm::Encoded);
        assert_eq!(pak.path_hash_seed, 12345);
        assert!(pak.phi.is_some() && pak.fdi.is_some());
        assert_eq!(pak.entries.len(), 2);
        assert_eq!(pak.entries[1].path, "Game/Content/Sub/b.bin");
        let out = extract_all(&bytes);
        assert_eq!(out[0], b"encoded stored");
        assert_eq!(out[1], b"encoded zlib encoded zlib");
    }

    #[test]
    fn adversarial_truncated_and_bad_magic() {
        let bytes = build_legacy(9, &[spec("Game/a.txt", b"x", 0)]);
        assert!(matches!(
            open_bytes(&bytes[..30]),
            Err(UeError::PakTooSmall)
        ));
        let mut bad = bytes.clone();
        let n = bad.len();
        bad[n - 205] ^= 0xFF; // the v9 magic's first byte
        assert!(matches!(open_bytes(&bad), Err(UeError::BadPakMagic)));
        // Truncated mid-index: the footer still parses but the
        // index region overruns the file.
        assert!(open_bytes(&bytes[..bytes.len() / 2]).is_err());
    }

    #[test]
    fn adversarial_unknown_version_refused_by_name() {
        let mut bytes = build_encoded(&[spec("Game/a.txt", b"x", 0)], &EncodedOpts::default());
        let n = bytes.len();
        bytes[n - 204 + 4..n - 204 + 8].copy_from_slice(&10u32.to_le_bytes());
        assert!(matches!(
            open_bytes(&bytes),
            Err(UeError::UnsupportedPakVersion(10))
        ));
    }

    #[test]
    fn adversarial_encrypted_index_refused() {
        let mut bytes = build_legacy(9, &[spec("Game/a.txt", b"x", 0)]);
        let n = bytes.len();
        bytes[n - 222 + 16] = 1; // the v9 encrypted-index flag
        assert!(matches!(
            open_bytes(&bytes),
            Err(UeError::ContainerEncrypted)
        ));
    }

    #[test]
    fn adversarial_oversize_count_refused() {
        // Rewrite a legacy index's count past the cap and
        // re-sign the index so the cap, not the hash, refuses.
        let mut bytes = build_legacy(9, &[spec("Game/a.txt", b"x", 0)]);
        let footer_at = bytes.len() - 222;
        let index_offset = i64::from_le_bytes(
            bytes[footer_at + 17 + 8..footer_at + 17 + 16]
                .try_into()
                .unwrap(),
        ) as usize;
        // mount "../../../" is a 14-byte FString; count follows.
        let count_at = index_offset + 14;
        bytes[count_at..count_at + 4].copy_from_slice(&300_001i32.to_le_bytes());
        let index_size = i64::from_le_bytes(
            bytes[footer_at + 17 + 16..footer_at + 17 + 24]
                .try_into()
                .unwrap(),
        ) as usize;
        let digest = sha1(&bytes[index_offset..index_offset + index_size]);
        bytes[footer_at + 17 + 24..footer_at + 17 + 44].copy_from_slice(&digest);
        assert!(matches!(
            open_bytes(&bytes),
            Err(UeError::CountOverCap { .. })
        ));
    }

    #[test]
    fn adversarial_index_sha_mismatch_refused() {
        let mut bytes = build_legacy(9, &[spec("Game/a.txt", b"x", 0)]);
        let footer_at = bytes.len() - 222;
        let index_offset = i64::from_le_bytes(
            bytes[footer_at + 17 + 8..footer_at + 17 + 16]
                .try_into()
                .unwrap(),
        ) as usize;
        bytes[index_offset + 20] ^= 0xFF;
        assert!(matches!(
            open_bytes(&bytes),
            Err(UeError::PakIndexHashMismatch)
        ));
    }

    #[test]
    fn adversarial_missing_fdi_refused() {
        let bytes = build_encoded(
            &[spec("Game/a.txt", b"x", 0)],
            &EncodedOpts {
                with_fdi: false,
                ..EncodedOpts::default()
            },
        );
        assert!(matches!(
            open_bytes(&bytes),
            Err(UeError::PakNoDirectoryIndex)
        ));
    }

    #[test]
    fn adversarial_corrupt_encoded_entry_refused() {
        // Corrupt the first segment's bitfield: a block count
        // of 0xFFFF defeats the Layout P shape, and the
        // standard layout's fields then overrun the 20-byte
        // segment at index parse.
        let mut bytes = build_encoded(
            &[spec("Game/a.bin", b"payload", 1)],
            &EncodedOpts::default(),
        );
        let footer_at = bytes.len() - 221;
        let index_offset = i64::from_le_bytes(
            bytes[footer_at + 17 + 8..footer_at + 17 + 16]
                .try_into()
                .unwrap(),
        ) as usize;
        let index_size = i64::from_le_bytes(
            bytes[footer_at + 17 + 16..footer_at + 17 + 24]
                .try_into()
                .unwrap(),
        ) as usize;
        // Index layout: mount FString (14 bytes for
        // "../../../"), count (4), seed (8), PHI aux (40),
        // FDI aux (40), blob length (4), then the blob; the
        // first segment starts the blob.
        let blob_at = index_offset + 14 + 4 + 8 + 40 + 40 + 4;
        let mut bf = u32::from_le_bytes(bytes[blob_at..blob_at + 4].try_into().unwrap());
        bf = (bf & !(0xFFFF << 6)) | (0xFFFF << 6);
        bytes[blob_at..blob_at + 4].copy_from_slice(&bf.to_le_bytes());
        // Re-sign the index so the segment decode itself,
        // not the hash, is what refuses.
        let digest = sha1(&bytes[index_offset..index_offset + index_size]);
        bytes[footer_at + 17 + 24..footer_at + 17 + 44].copy_from_slice(&digest);
        assert!(matches!(open_bytes(&bytes), Err(UeError::Truncated { .. })));
    }

    #[test]
    fn adversarial_hash_mismatched_entry_refused() {
        let mut bytes = build_legacy(9, &[spec("Game/a.txt", b"payload bytes", 0)]);
        bytes[60] ^= 0xFF; // inside the stored payload
        let mut pak = open_bytes(&bytes).expect("open");
        assert!(matches!(
            pak.extract(0, None),
            Err(UeError::PakEntryHashMismatch(_))
        ));
    }

    #[test]
    fn adversarial_header_twin_mismatch_refused() {
        let mut bytes = build_legacy(9, &[spec("Game/a.txt", b"payload bytes", 0)]);
        bytes[28] ^= 0xFF; // the data-area header's SHA-1
        let mut pak = open_bytes(&bytes).expect("open");
        assert!(matches!(
            pak.extract(0, None),
            Err(UeError::PakHeaderMismatch(_))
        ));
    }

    #[test]
    fn adversarial_encrypted_bit_entry_refused() {
        let bytes = build_encoded(
            &[spec("Game/a.bin", b"secret payload", 1)],
            &EncodedOpts {
                encrypted_entry: Some(0),
                ..EncodedOpts::default()
            },
        );
        let mut pak = open_bytes(&bytes).expect("open");
        assert!(pak.entries[0].encrypted_bit);
        assert!(matches!(
            pak.extract(0, None),
            Err(UeError::PakEntryEncrypted(_))
        ));
    }

    #[test]
    fn adversarial_gzip_entry_refused_by_name() {
        let bytes = build_encoded(
            &[spec("Game/a.bin", b"not really gzip", 1)],
            &EncodedOpts {
                slots: ["Gzip", "", "", "", ""],
                ..EncodedOpts::default()
            },
        );
        let mut pak = open_bytes(&bytes).expect("open");
        // The fixture's stored bytes are a zlib stream under
        // a Gzip slot name; the SHA-1 verifies, then the
        // method refuses by name before any decode.
        assert!(matches!(
            pak.extract(0, None),
            Err(UeError::UnsupportedCompression(ref m)) if m == "Gzip"
        ));
    }
}
